import type { NodeId } from "@vangogh/engine";
import { inInstance, takesLayers } from "./kinds";
import type { SceneDoc } from "./geometry";

/*
 * Drag and drop in the layers panel (Figma behavior): rows are listed topmost first. Dropping on
 * the upper half of a row puts the layers above it, the lower half below it, and the middle of a
 * frame or group row puts them inside it, on top. Below an expanded container means "first child".
 */

export type DropZone = "above" | "below" | "into";

export interface LayerDrop {
  parent: NodeId;
  /** Position among the parent's other children (0 = bottom), as `node.move` expects. */
  position: number;
}

const isContainer = (doc: SceneDoc, id: NodeId) => {
  const k = doc.get(id)?.kind;
  return k === "frame" || k === "group";
};

/** Which zone of a row the pointer is in (`y` from the row's top, `h` its height). */
export function zoneAt(doc: SceneDoc, rowId: NodeId, y: number, h: number): DropZone {
  if (isContainer(doc, rowId)) {
    if (y < h * 0.25) return "above";
    if (y > h * 0.75) return "below";
    return "into";
  }
  return y < h / 2 ? "above" : "below";
}

function insideDragged(doc: SceneDoc, id: NodeId, dragged: ReadonlySet<NodeId>): boolean {
  for (let cur: NodeId | null | undefined = id; cur; cur = doc.get(cur)?.parent) if (dragged.has(cur)) return true;
  return false;
}

/** Where dropping `dragged` on `rowId` in `zone` puts them, or null if it can't go there. */
export function dropTarget(doc: SceneDoc, dragged: readonly NodeId[], rowId: NodeId, zone: DropZone, expanded: Readonly<Record<NodeId, boolean>>): LayerDrop | null {
  const set = new Set(dragged);
  const row = doc.get(rowId);
  if (!row || insideDragged(doc, rowId, set)) return null;
  const others = (parent: NodeId) => doc.children(parent).filter((c) => !set.has(c));
  let parent: NodeId;
  let position: number;
  if (zone === "into" || (zone === "below" && isContainer(doc, rowId) && expanded[rowId] && doc.children(rowId).length > 0)) {
    parent = rowId;
    position = others(rowId).length;
  } else {
    if (!row.parent) return null;
    parent = row.parent;
    const idx = others(parent).indexOf(rowId);
    position = zone === "above" ? idx + 1 : idx;
  }
  const p = doc.get(parent);
  if (!p || (!takesLayers(p) && p.kind !== "group" && p.kind !== "page")) return null;
  // Layers of an instance stay where its main puts them; nothing goes into a group inside one.
  if (p.instanceSource || dragged.some((id) => inInstance(doc.get(id)))) return null;
  // A no-op (a single layer dropped where it already is) isn't worth an undo step. Among the
  // other children, a layer's current position is simply its index.
  if (dragged.length === 1 && doc.get(dragged[0]!)?.parent === parent && doc.children(parent).indexOf(dragged[0]!) === position) return null;
  return { parent, position };
}

/**
 * Dragging a page in the pages list: `insertBefore` is the slot the pointer is over in the full
 * list (0 = before the first page, n = after the last). Returns the `page.reorder` position (an
 * index among the *other* pages), or null when the page wouldn't move.
 */
export function pageDropPosition(pages: readonly NodeId[], id: NodeId, insertBefore: number): number | null {
  const from = pages.indexOf(id);
  if (from < 0) return null;
  const slot = Math.max(0, Math.min(pages.length, insertBefore));
  const position = slot > from ? slot - 1 : slot;
  return position === from ? null : position;
}
