import type { Node, NodeId } from "@vangogh/engine";
import type { SceneDoc } from "../doc/geometry";

export interface LayerRowData {
  id: NodeId;
  depth: number;
  hasChildren: boolean;
  /** While searching: shown only as the path to a match (dimmed). */
  context?: boolean;
}

/**
 * Flatten the visible part of the tree into rows — topmost layer first, like Figma — which is
 * the shape a virtualized list needs.
 */
export function flattenTree(doc: SceneDoc, root: NodeId, expanded: Record<NodeId, boolean>): LayerRowData[] {
  const rows: LayerRowData[] = [];
  const walk = (id: NodeId, depth: number) => {
    const kids = doc.children(id);
    rows.push({ id, depth, hasChildren: kids.length > 0 });
    if (expanded[id]) for (let i = kids.length - 1; i >= 0; i--) walk(kids[i]!, depth + 1);
  };
  const top = doc.children(root);
  for (let i = top.length - 1; i >= 0; i--) walk(top[i]!, 0);
  return rows;
}

/** A layer matches a search by name or text content (case-insensitive). */
function layerMatches(n: Node, q: string): boolean {
  const lc = q.toLowerCase();
  return n.name.toLowerCase().includes(lc) || (n.text?.characters.toLowerCase().includes(lc) ?? false);
}

/**
 * Search rows: every matching layer with the layers above it for context (dimmed), whatever is
 * collapsed, topmost first like the tree.
 */
export function filterTree(doc: SceneDoc, root: NodeId, query: string, include: (n: Node) => boolean = () => true): { rows: LayerRowData[]; matches: number } {
  const rows: LayerRowData[] = [];
  const emitted = new Set<NodeId>();
  let matches = 0;
  const walk = (id: NodeId, depth: number, path: LayerRowData[]) => {
    const n = doc.get(id);
    if (!n) return;
    const kids = doc.children(id);
    const row: LayerRowData = { id, depth, hasChildren: kids.length > 0 };
    if (include(n) && (!query || layerMatches(n, query))) {
      matches += 1;
      // Emit the not-yet-shown ancestors first.
      for (const p of path) if (!emitted.has(p.id)) { rows.push(p); emitted.add(p.id); }
      rows.push(row);
      emitted.add(id);
    } else row.context = true;
    for (let i = kids.length - 1; i >= 0; i--) walk(kids[i]!, depth + 1, [...path, row]);
  };
  const top = doc.children(root);
  for (let i = top.length - 1; i >= 0; i--) walk(top[i]!, 0, []);
  return { rows, matches };
}

export const FILTERS = ["All layers", "Pending changes", "Locked", "Hidden", "Screens", "Row layout", "Column layout", "Instances", "Text", "Rectangles"] as const;
export type LayerFilter = typeof FILTERS[number];

export function matchesFilter(filter: LayerFilter, node: Node, root: NodeId, changes?: ReadonlySet<NodeId>) {
  switch (filter) {
    case "Pending changes": return !!changes?.has(node.id);
    case "Locked": return node.locked;
    case "Hidden": return !node.visible;
    case "Screens": return node.kind === "frame" && node.parent === root;
    case "Row layout": return node.autoLayout?.mode === "horizontal";
    case "Column layout": return node.autoLayout?.mode === "vertical";
    case "Instances": return node.kind === "instance";
    case "Text": return node.kind === "text";
    case "Rectangles": return node.kind === "rectangle";
    default: return true;
  }
}
