import type { NodeId } from "@vangogh/engine";
import type { SceneDoc } from "./geometry";

/*
 * Masks (P3.5, Figma's model; Rust: `draw_siblings` in crates/vangogh-render/src/lib.rs): a visible
 * layer with `mask` isn't drawn itself; the siblings above it, up to the next visible mask, show
 * only where it is. Hidden masks mask nothing.
 */

interface MaskBlock {
  /** The mask of this block, or null for unmasked layers. */
  mask: NodeId | null;
  kids: NodeId[];
}

const isMask = (doc: Pick<SceneDoc, "get">, id: NodeId) => {
  const n = doc.get(id);
  return !!n && n.visible && !!n.mask;
};

/** Siblings (bottom to top) grouped by the mask that applies to them, in paint order. */
export function maskBlocks(doc: Pick<SceneDoc, "get">, kids: readonly NodeId[]): MaskBlock[] {
  const out: MaskBlock[] = [];
  let current: MaskBlock | null = null;
  for (const k of kids) {
    if (isMask(doc, k)) {
      current = { mask: k, kids: [] };
      out.push(current);
    } else if (current) current.kids.push(k);
    else {
      const last = out.at(-1);
      if (last && last.mask === null) last.kids.push(k);
      else out.push({ mask: null, kids: [k] });
    }
  }
  return out;
}

/** The mask that applies to each of `kids` (siblings, bottom to top; null when none), in one pass. */
export function masksOf(doc: Pick<SceneDoc, "get">, kids: readonly NodeId[]): (NodeId | null)[] {
  let mask: NodeId | null = null;
  return kids.map((k) => {
    const applies = mask;
    if (isMask(doc, k)) mask = k;
    return applies;
  });
}

export const isVisibleMask = isMask;

const BLACK = { type: "solid" as const, color: { r: 0, g: 0, b: 0, a: 1 }, opacity: 1, visible: true };

/** Kinds whose vector mask is their own outline (others mask by alpha). */
export const OUTLINE_MASK_KINDS = new Set(["rectangle", "ellipse", "polygon", "star", "vector", "frame"]);

/** A vector mask draws the layer's outline filled solid: its paint, strokes and effects don't count. */
export function outlineMaskNode<N extends { fills: unknown[]; strokes: unknown[]; effects?: unknown; opacity: number; blendMode?: unknown }>(n: N): N {
  return { ...n, fills: [BLACK], strokes: [], effects: undefined, opacity: 1, blendMode: undefined };
}
