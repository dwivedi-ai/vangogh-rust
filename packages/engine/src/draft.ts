import type { DocMirror } from "./doc";
import type { NodeId, Op, Pick } from "./generated";

/**
 * What an AI draft would do to the current document: the document with the draft applied, and
 * which layers it adds, changes and removes (for ghost outlines and Before/After review).
 */
export interface DraftPreview {
  /** The live document with the draft's ops applied (the "After" view). */
  readonly doc: DocMirror;
  /** Layers the draft creates (including their descendants). */
  readonly added: ReadonlySet<NodeId>;
  /** Existing layers whose properties or position change. */
  readonly changed: ReadonlySet<NodeId>;
  /** Existing layers the draft deletes: only the top of each deleted subtree. */
  readonly removed: ReadonlySet<NodeId>;
  /** Ops that no longer apply (their target was deleted or moved meanwhile). */
  readonly failed: number;
  /** Distinct changes: new layer trees + changed layers + removed layer trees. */
  readonly count: number;
}

/** Apply `ops` (staged against an earlier version) to a copy of `base`. Never throws. */
export function previewDraft(base: DocMirror, ops: readonly Op[]): DraftPreview {
  const doc = base.clone();
  const { changes, failed } = doc.applyLenient(ops);
  const added = new Set<NodeId>();
  for (const id of changes.created) if (doc.get(id)) added.add(id);
  const removed = new Set<NodeId>();
  const deleted = new Set(changes.deleted);
  for (const id of changes.deleted) {
    // Only nodes that exist in the base count (not ones the draft created and then deleted),
    // and only the roots of deleted subtrees.
    const n = base.get(id);
    if (!n || (n.parent && deleted.has(n.parent))) continue;
    removed.add(id);
  }
  const changed = new Set<NodeId>();
  for (const id of changes.updated) if (!added.has(id) && !deleted.has(id) && base.get(id)) changed.add(id);
  const count = rootsOf(doc, added).length + changed.size + removed.size;
  return { doc, added, changed, removed, failed, count };
}

/** Ids the draft created whose parent was not also created: the visible roots of new content. */
export function addedRoots(p: DraftPreview): NodeId[] {
  return rootsOf(p.doc, p.added);
}

function rootsOf(doc: DocMirror, added: ReadonlySet<NodeId>): NodeId[] {
  return [...added].filter((id) => {
    const parent = doc.get(id)?.parent;
    return !parent || !added.has(parent);
  });
}

const opTarget = (op: Op): NodeId => (op.op === "create" ? op.node.id : op.id);

/**
 * Split staged ops into [picked, rest], keeping their order — the server's `pick_ops`
 * (crates/vangogh-doc/src/draft.rs), so a client can show a partial accept/reject before it lands.
 * Picking a layer the draft created also picks the draft-created layers above it (its parents
 * must exist) and inside it (it is accepted whole).
 */
export function pickOps(ops: readonly Op[], picks: readonly Pick[], orderOwner?: (op: Op) => Op | undefined): [Op[], Op[]] {
  const created = new Map<NodeId, NodeId | null>();
  for (const op of ops) if (op.op === "create") created.set(op.node.id, op.node.parent ?? null);
  const direct = new Map<NodeId, readonly string[] | null>(picks.map((p) => [p.id, p.paths ?? null]));
  const selected = (paths: readonly string[], path: string) => paths.some((p) => p === path || path.startsWith(p + "."));
  const matched = new Set<NodeId>();
  for (const op of ops) {
    if (op.op === "set" && selected(direct.get(op.id) ?? [], op.path)) matched.add(op.id);
  }
  const children = new Map<NodeId, NodeId[]>();
  for (const [id, parent] of created) {
    if (!parent) continue;
    if (!children.has(parent)) children.set(parent, []);
    children.get(parent)!.push(id);
  }
  // A created tree travels together. Don't pull a new child into a
  // decision about its existing parent. Every ID is visited at most once.
  const whole = new Set<NodeId>();
  const todo = [...direct.keys()].filter(id => !direct.get(id) || matched.has(id));
  while (todo.length) {
    const id = todo.pop()!;
    if (whole.has(id) || !created.has(id)) continue;
    whole.add(id);
    const parent = created.get(id);
    if (parent) todo.push(parent);
    for (const child of children.get(id) ?? []) todo.push(child);
  }
  const picked = (op: Op) => {
    const id = opTarget(op);
    if (whole.has(id)) return true;
    if (!direct.has(id)) return false;
    const paths = direct.get(id);
    if (!paths) return true;
    return op.op === "move" ? matched.has(id) : op.op === "set" && selected(paths, op.path);
  };
  const a: Op[] = [];
  const b: Op[] = [];
  // A conversion can reverse the child order and the stacking direction
  // together. The server identifies which edits belong to that decision.
  for (const op of ops) (picked(orderOwner?.(op) ?? op) ? a : b).push(op);
  return [a, b];
}
