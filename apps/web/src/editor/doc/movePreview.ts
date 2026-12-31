import { invert, multiply, type Affine, type DocMirror, type Node, type NodeId, type Op } from "@vangogh/engine";
import { parentDelta, translated, worldTransform } from "./geometry";

/*
 * Previews for drags that change the layer tree, built as a copy of the document so the scene
 * draws them exactly (clipping, stacking): dropping layers into another frame, and Alt-drag
 * duplicates. Mirrors what `node.translate {parent}` and `node.duplicate` do on the server.
 */

const shift = (dx: number, dy: number): Affine => ({ a: 1, b: 0, c: 0, d: 1, e: dx, f: dy });

/** Keys that sort after `index` (and after each other): "aV", "aW", … */
const after = (index: string, i: number) => `${index}${String.fromCharCode(86 + i)}`;

/**
 * Move `ids` by a page-space offset into `parent` (on top), keeping their canvas position. The
 * moves come first, then the positions: while a drag goes on only the positions change, which the
 * canvas engine sets again without rebuilding its preview.
 */
export function reparentOps(doc: DocMirror, ids: readonly NodeId[], parent: NodeId, dx: number, dy: number): Op[] {
  const kids = doc.children(parent).filter((c) => !ids.includes(c));
  const last = kids.length ? doc.get(kids[kids.length - 1]!)!.index : "a";
  const target = doc.get(parent);
  const inv = target && target.kind !== "page" ? invert(worldTransform(doc, parent)) : { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };
  const moves: Op[] = [];
  const positions: Op[] = [];
  ids.forEach((id, i) => {
    const n = doc.get(id);
    if (!n || !inv) return;
    if (n.parent === parent) {
      const d = parentDelta(doc, id, dx, dy);
      positions.push({ op: "set", id, path: "transform", value: translated(n.transform, d.x, d.y) });
      return;
    }
    const local = multiply(inv, multiply(shift(dx, dy), worldTransform(doc, id)));
    moves.push({ op: "move", id, parent, index: after(last, i) });
    positions.push({ op: "set", id, path: "transform", value: local });
  });
  return [...moves, ...positions];
}

/**
 * Alt-drag: copies of `ids` stay where the originals were while the originals move by the
 * offset (on release `node.duplicate` creates the real copies at the offset and selects them, so
 * the result looks the same). Copies get temporary `dup:` ids. The positions come last, as in
 * `reparentOps`.
 */
export function duplicateOps(doc: DocMirror, ids: readonly NodeId[], dx: number, dy: number): Op[] {
  const ops: Op[] = [];
  const positions: Op[] = [];
  let k = 0;
  for (const id of ids) {
    const root = doc.get(id);
    if (!root?.parent) continue;
    const map = new Map<NodeId, NodeId>();
    for (const sid of doc.subtree(id)) map.set(sid, `dup:${++k}`);
    for (const sid of doc.subtree(id)) {
      const n = doc.get(sid)!;
      const copy: Node = { ...n, id: map.get(sid)!, parent: sid === id ? n.parent : map.get(n.parent!)! };
      ops.push({ op: "create", node: copy });
    }
    // The moving original draws above the copy left behind (the real copy lands on top too).
    ops.push({ op: "move", id, parent: root.parent, index: `${root.index}!` });
    const d = parentDelta(doc, id, dx, dy);
    positions.push({ op: "set", id, path: "transform", value: translated(root.transform, d.x, d.y) });
  }
  return [...ops, ...positions];
}

/** The document with `ops` applied (ops that don't fit are skipped). */
export function previewDoc(doc: DocMirror, ops: readonly Op[]): DocMirror {
  const copy = doc.clone();
  copy.applyLenient(ops);
  return copy;
}
