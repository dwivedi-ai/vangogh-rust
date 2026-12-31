import type { Node, NodeId } from "@vangogh/engine";
import type { Overrides, SceneDoc } from "./geometry";
import { frameLike } from "./kinds";
import type { Reorder } from "./preview";

/** Both layout passes must see the same frame settings, including a preview that clears auto layout. */
export function previewLayout(doc: SceneDoc, id: NodeId, explicit: Overrides) {
  const n = doc.get(id);
  if (!n || !frameLike(n)) return null;
  const o = explicit[id];
  return o && "autoLayout" in o ? o.autoLayout : n.autoLayout;
}

const MAX_SUBTREE = 4000;

/** The top of the auto-layout chain `id` belongs to (itself or an ancestor), if any. */
export function chainRoot(doc: SceneDoc, id: NodeId, al: (id: NodeId) => boolean): NodeId | null {
  const n = doc.get(id);
  if (!n) return null;
  let r: NodeId | null = al(id) ? id : n.parent && al(n.parent) ? n.parent : null;
  if (!r) return null;
  for (let p = doc.get(r)?.parent; p && al(p); p = doc.get(p)?.parent) r = p;
  return r;
}

/**
 * A fractional index for the `i`-th child of a preview reorder, in order. Indexes may not end in
 * "0" (`FractionalIndex::is_valid`): a closing "V" keeps every one valid ("a00000" made the layout
 * pass reject the whole subtree, so reorder previews didn't re-lay out).
 */
export const syntheticIndex = (i: number) => `a${String(i).padStart(5, "0")}V`;

/** The subtree under `root` as the document has it (root first); null past `MAX_SUBTREE` layers. */
export function subtreeNodes(doc: SceneDoc, root: NodeId): Node[] | null {
  const out: Node[] = [];
  const walk = (id: NodeId) => {
    const n = doc.get(id);
    if (!n || out.length > MAX_SUBTREE) return;
    out.push(n);
    for (const k of doc.children(id)) walk(k);
  };
  walk(root);
  return out.length > MAX_SUBTREE ? null : out;
}

/**
 * The layers of a subtree (`inside`) that a preview changes, as it makes them: its explicit
 * overrides, and a reorder as synthetic indexes (the given flow order, the rest after).
 */
export function changedNodes(doc: SceneDoc, inside: ReadonlySet<NodeId>, explicit: Overrides, order: Reorder | null): Node[] {
  const out = new Map<NodeId, Node>();
  for (const [id, o] of Object.entries(explicit)) {
    const n = inside.has(id) ? doc.get(id) : undefined;
    if (!n || !o) continue;
    const { editing: _e, ...props } = o;
    out.set(id, { ...n, ...props } as Node);
  }
  if (order && inside.has(order.parent)) {
    const kids = doc.children(order.parent);
    const rest = kids.filter((k) => !order.ids.includes(k));
    [...order.ids.filter((k) => kids.includes(k)), ...rest].forEach((k, i) => {
      const n = out.get(k) ?? doc.get(k);
      if (n) out.set(k, { ...n, index: syntheticIndex(i) });
    });
  }
  return [...out.values()];
}
