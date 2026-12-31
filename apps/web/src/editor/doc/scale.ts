import type { GridTrack, Node, NodeId } from "@vangogh/engine";
import constants from "../../../../../packages/engine/contracts/constants.json";
import { topLevelIds } from "./selection";
import { scaledLength } from "./richText";
import { selectionBounds, worldTransform, type NodeOverride, type Point, type SceneDoc } from "./geometry";

/*
 * Scale tool (K, TODO P3.8): the live preview of `node.scale` — layers and everything about them
 * scaled by one factor about a page point. Mirrors crates/vangogh-commands/src/scale.rs (same
 * rules, same test numbers); auto-sizing text is re-measured when the command is applied.
 */

const { maxEffectPx: MAX_EFFECT_PX, maxLayoutPx: MAX_LAYOUT_PX, maxStrokePx, maxVertexRadius, minTileScale, maxTileScale, maxFontSize } = constants;

/** A node's own properties scaled by `k` (the caller places it). */
export function scaledProps(n: Node, k: number): NodeOverride {
  const px = (v: number) => Math.min(MAX_EFFECT_PX, Math.max(-MAX_EFFECT_PX, v * k));
  const out: NodeOverride = {
    size: { w: n.size.w * k, h: n.size.h * k },
    strokeWeight: n.strokeWeight * k,
    cornerRadius: n.cornerRadius * k,
  };
  if (n.vector?.vertices.some((v) => v.cornerRadius != null)) {
    const vertices = n.vector.vertices.map((v) =>
      v.cornerRadius == null ? v : { ...v, cornerRadius: Math.min(maxVertexRadius, v.cornerRadius * k) },
    );
    out.vector = { ...n.vector, vertices };
  }
  if (n.strokeStyle) {
    const stroke = (v: number) => Math.min(maxStrokePx, v * k);
    const w = n.strokeStyle.weights;
    out.strokeStyle = {
      ...n.strokeStyle,
      dashes: n.strokeStyle.dashes.map(stroke),
      ...(w ? { weights: { top: stroke(w.top), right: stroke(w.right), bottom: stroke(w.bottom), left: stroke(w.left) } } : {}),
    };
  }
  if (n.effects) {
    out.effects = n.effects.map((e) =>
      e.type === "dropShadow" || e.type === "innerShadow" ? { ...e, x: px(e.x), y: px(e.y), blur: Math.max(0, px(e.blur)), spread: px(e.spread) } : { ...e, blur: Math.max(0, px(e.blur)) },
    );
  }
  const tile = (ps: Node["fills"]) => ps.map((p) => (p.type === "image" && p.scaleMode === "tile" ? { ...p, scale: Math.min(maxTileScale, Math.max(minTileScale, (p.scale ?? 1) * k)) } : p));
  if (n.fills.some((p) => p.type === "image")) out.fills = tile(n.fills);
  if (n.strokes.some((p) => p.type === "image")) out.strokes = tile(n.strokes);
  // Auto layout re-lays the layer out, so its spacing and limits scale with it.
  const lpx = (v: number) => Math.min(MAX_LAYOUT_PX, Math.max(-MAX_LAYOUT_PX, v * k));
  if (n.autoLayout) {
    const al = n.autoLayout;
    const p = al.padding;
    const track = (t: GridTrack): GridTrack => (t.kind === "fixed" ? { ...t, size: lpx(t.size) } : t);
    out.autoLayout = {
      ...al,
      gap: lpx(al.gap),
      crossGap: lpx(al.crossGap),
      padding: { top: lpx(p.top), right: lpx(p.right), bottom: lpx(p.bottom), left: lpx(p.left) },
      ...(al.grid ? { grid: { ...al.grid, columnGap: lpx(al.grid.columnGap), rowGap: lpx(al.grid.rowGap), columns: al.grid.columns.map(track), rows: al.grid.rows.map(track) } } : {}),
    };
  }
  if (n.layout) {
    const l = { ...n.layout };
    for (const key of ["minW", "maxW", "minH", "maxH"] as const) {
      const v = l[key];
      if (v != null) l[key] = lpx(v);
    }
    out.layout = l;
  }
  if (n.text) {
    const t = n.text;
    const size = (v: number) => Math.min(maxFontSize, Math.max(0.01, v * k));
    out.text = {
      ...t,
      fontSize: size(t.fontSize),
      // Px scales; a percentage of the font size follows the scaled size by itself (Rust `scaled`).
      lineHeight: t.lineHeight == null ? t.lineHeight : scaledLength(t.lineHeight, k),
      letterSpacing: scaledLength(t.letterSpacing, k),
      ...(t.paragraphSpacing ? { paragraphSpacing: t.paragraphSpacing * k } : {}),
      ...(t.paragraphIndent ? { paragraphIndent: t.paragraphIndent * k } : {}),
      ...(t.runs ? { runs: t.runs.map((r) => ({ ...r, style: { ...r.style, ...(r.style.fontSize != null ? { fontSize: size(r.style.fontSize) } : {}), ...(r.style.letterSpacing != null ? { letterSpacing: scaledLength(r.style.letterSpacing, k) } : {}) } })) } : {}),
    };
  }
  return out;
}

function subtree(doc: SceneDoc, id: NodeId): NodeId[] {
  const out = [id];
  for (const c of doc.children(id)) out.push(...subtree(doc, c));
  return out;
}

/** Preview overrides for scaling `ids` by `k` about page point `origin`. */
export function scaleOverrides(doc: SceneDoc, ids: readonly NodeId[], k: number, origin: Point): Record<NodeId, NodeOverride> {
  const out: Record<NodeId, NodeOverride> = {};
  for (const id of topLevelIds(doc, ids)) {
    const n = doc.get(id);
    if (!n || n.locked) continue;
    const world = worldTransform(doc, id);
    const to = { x: origin.x + (world.e - origin.x) * k, y: origin.y + (world.f - origin.y) * k };
    // Into the parent's space: inverse of the parent's world transform.
    const p = n.parent ? worldTransform(doc, n.parent) : { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };
    const det = p.a * p.d - p.b * p.c || 1;
    const dx = to.x - p.e;
    const dy = to.y - p.f;
    const local = { x: (p.d * dx - p.c * dy) / det, y: (-p.b * dx + p.a * dy) / det };
    out[id] = { ...scaledProps(n, k), transform: { ...n.transform, e: local.x, f: local.y } };
    for (const d of subtree(doc, id).slice(1)) {
      const dn = doc.get(d);
      if (dn) out[d] = { ...scaledProps(dn, k), transform: { ...dn.transform, e: dn.transform.e * k, f: dn.transform.f * k } };
    }
  }
  return out;
}

/** The selection's page bounds and the point a handle scales about (Alt: the center). */
export function scaleOrigin(doc: SceneDoc, ids: readonly NodeId[], handle: string, center: boolean): { bounds: { x: number; y: number; w: number; h: number }; origin: Point } | null {
  const b = selectionBounds(doc, topLevelIds(doc, ids));
  if (!b) return null;
  if (center) return { bounds: b, origin: { x: b.x + b.w / 2, y: b.y + b.h / 2 } };
  const x = handle.includes("w") ? b.x + b.w : handle.includes("e") ? b.x : b.x + b.w / 2;
  const y = handle.includes("n") ? b.y + b.h : handle.includes("s") ? b.y : b.y + b.h / 2;
  return { bounds: b, origin: { x, y } };
}

/** The factor a handle drag of (dx, dy) page px gives (proportional; the larger relative change wins). */
export function scaleFactor(handle: string, bounds: { w: number; h: number }, dx: number, dy: number, center: boolean): number {
  const m = center ? 2 : 1;
  const kx = handle.includes("e") ? 1 + (dx * m) / bounds.w : handle.includes("w") ? 1 - (dx * m) / bounds.w : null;
  const ky = handle.includes("s") ? 1 + (dy * m) / bounds.h : handle.includes("n") ? 1 - (dy * m) / bounds.h : null;
  const k = kx !== null && ky !== null ? (Math.abs(kx - 1) >= Math.abs(ky - 1) ? kx : ky) : (kx ?? ky ?? 1);
  return Math.min(100, Math.max(0.01, k));
}
