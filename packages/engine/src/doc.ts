import type { Affine, Document, Node, NodeId, NodeKind, Op, Rect, Transaction } from "./generated";

export const ROOT_ID: NodeId = "0:0";

/** Kinds drawn on a canvas (Rust `NodeKind::is_scene`): not the document, pages or definitions. */
export function isSceneKind(kind: NodeKind): boolean {
  switch (kind) {
    case "document":
    case "page":
    case "definitions":
    case "variableCollection":
    case "variable":
    case "style":
      return false;
    default:
      return true;
  }
}

/** Frames and the kinds that are frames with more to them (Rust `NodeKind::is_frame_like`). */
export function isFrameLike(kind: NodeKind): boolean {
  return kind === "frame" || kind === "component" || kind === "componentSet" || kind === "instance";
}

const NO_CHILDREN: readonly NodeId[] = Object.freeze([]);

const isComponentKind = (n: Node) => n.kind === "component" || n.kind === "componentSet";

export const IDENTITY: Affine = { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };

/** Ordering of node ids, identical to Rust's `NodeId: Ord` (session, then counter — numerically). */
export function compareNodeIds(x: NodeId, y: NodeId): number {
  const [xs = 0, xc = 0] = x.split(":").map(Number);
  const [ys = 0, yc = 0] = y.split(":").map(Number);
  return xs - ys || xc - yc;
}

/** Sibling order: fractional index (byte order), then id. Matches `vangogh-doc`. */
function compareSiblings(a: Node, b: Node): number {
  if (a.index < b.index) return -1;
  if (a.index > b.index) return 1;
  return compareNodeIds(a.id, b.id);
}

export function multiply(m: Affine, n: Affine): Affine {
  return {
    a: m.a * n.a + m.c * n.b,
    b: m.b * n.a + m.d * n.b,
    c: m.a * n.c + m.c * n.d,
    d: m.b * n.c + m.d * n.d,
    e: m.a * n.e + m.c * n.f + m.e,
    f: m.b * n.e + m.d * n.f + m.f,
  };
}

export function invert(m: Affine): Affine | null {
  const det = m.a * m.d - m.b * m.c;
  if (Math.abs(det) < 1e-12) return null;
  const k = 1 / det;
  return {
    a: m.d * k,
    b: -m.b * k,
    c: -m.c * k,
    d: m.a * k,
    e: (m.c * m.f - m.d * m.e) * k,
    f: (m.b * m.e - m.a * m.f) * k,
  };
}

export function apply(m: Affine, x: number, y: number): { x: number; y: number } {
  return { x: m.a * x + m.c * y + m.e, y: m.b * x + m.d * y + m.f };
}

/** Axis-aligned bounds of the local rect (0, 0, w, h) under `m`. */
export function boundsOf(m: Affine, w: number, h: number): Rect {
  const wx = m.a * w, hx = m.c * h;
  const wy = m.b * w, hy = m.d * h;
  return {
    x: m.e + Math.min(0, wx) + Math.min(0, hx),
    y: m.f + Math.min(0, wy) + Math.min(0, hy),
    w: Math.abs(wx) + Math.abs(hx),
    h: Math.abs(wy) + Math.abs(hy),
  };
}

export interface ChangeSet {
  created: NodeId[];
  deleted: NodeId[];
  /** Nodes whose properties changed (including moved ones). */
  updated: NodeId[];
  /** Parents whose child lists changed. */
  reparented: NodeId[];
}

function setPath(target: Record<string, unknown>, path: string, value: unknown): void {
  const segs = path.split(".");
  let cur: Record<string, unknown> = target;
  for (let i = 0; i < segs.length - 1; i++) {
    const seg = segs[i]!;
    const next = cur[seg];
    const copy: Record<string, unknown> =
      next && typeof next === "object" ? { ...(next as Record<string, unknown>) } : {};
    cur[seg] = copy;
    cur = copy;
  }
  // `null` is Rust's `None`: the field is absent, exactly as a fresh `welcome` would have it.
  const last = segs[segs.length - 1]!;
  if (value === null) delete cur[last];
  else cur[last] = value;
}

/** The part of `Map` the mirror uses, so a clone can layer over its source. */
interface MapLike<K, V> {
  get(k: K): V | undefined;
  has(k: K): boolean;
  set(k: K, v: V): unknown;
  delete(k: K): boolean;
  entries(): IterableIterator<[K, V]>;
  values(): IterableIterator<V>;
  readonly size: number;
}

const GONE: unique symbol = Symbol("gone");

/**
 * A map that reads through to a base map and keeps its own writes and deletions: what makes
 * `DocMirror.clone()` O(1) (previews copy only what they change). Reads of untouched keys see the
 * base as it is now.
 */
class Layer<K, V> implements MapLike<K, V> {
  private readonly own = new Map<K, V | typeof GONE>();
  constructor(private readonly base: MapLike<K, V>) {}
  get(k: K): V | undefined {
    const v = this.own.get(k);
    return v === undefined ? this.base.get(k) : v === GONE ? undefined : v;
  }
  has(k: K): boolean {
    return this.get(k) !== undefined;
  }
  set(k: K, v: V): void {
    this.own.set(k, v);
  }
  delete(k: K): boolean {
    const had = this.has(k);
    this.own.set(k, GONE);
    return had;
  }
  *entries(): IterableIterator<[K, V]> {
    for (const [k, v] of this.base.entries()) if (!this.own.has(k)) yield [k, v];
    for (const [k, v] of this.own) if (v !== GONE) yield [k, v];
  }
  *values(): IterableIterator<V> {
    for (const [, v] of this.entries()) yield v;
  }
  get size(): number {
    let n = 0;
    for (const _ of this.entries()) n += 1;
    return n;
  }
}

/**
 * A read-optimized, client-side copy of a document that applies transactions the server has
 * already validated. Changed nodes and child lists get new object identities; unchanged ones
 * keep theirs, so UI code can compare by reference.
 */
export class DocMirror {
  private nodes: MapLike<NodeId, Node> = new Map();
  private kids: MapLike<NodeId, readonly NodeId[]> = new Map();
  /** Main components and component sets, kept as nodes change: what Assets lists without walking the document. */
  private comps: MapLike<NodeId, true> = new Map();
  version: number;
  /**
   * Changes whenever this mirror's content does (`apply`, `applyLenient`), including on clones
   * that `version` doesn't track: what derived caches (spatial indexes) key on.
   */
  revision = 0;
  /** Last revision that added, removed or changed text. Pair with the mirror identity. */
  textRevision = 0;
  /** On a clone: the mirror it was made from, and the ops applied to it since (`applyLenient`), in order. */
  private from: { source: DocMirror; ops: Op[] } | null = null;

  constructor(doc: Document, version = 0) {
    this.version = version;
    for (const [id, node] of Object.entries(doc.nodes)) {
      if (node) {
        this.nodes.set(id, node);
        if (isComponentKind(node)) this.comps.set(id, true);
      }
    }
    this.rebuildChildren();
  }

  get(id: NodeId): Node | undefined {
    return this.nodes.get(id);
  }

  children(id: NodeId): readonly NodeId[] {
    // A subtree deletion mid-batch must see children created or moved earlier.
    if (this.pendingKids?.has(id)) this.flushChildren(id);
    return this.kids.get(id) ?? NO_CHILDREN;
  }

  /** The pages, in order (Rust `Doc::pages`): the root's other child, `definitions`, isn't one. */
  pages(): readonly NodeId[] {
    if (this.pagesAt?.revision !== this.revision) {
      const ids = this.children(ROOT_ID).filter((id) => this.nodes.get(id)?.kind === "page");
      this.pagesAt = { revision: this.revision, ids };
    }
    return this.pagesAt.ids;
  }

  private pagesAt?: { revision: number; ids: readonly NodeId[] };

  /** Every main component and component set (any order), without walking the document. */
  componentIds(): NodeId[] {
    return [...this.comps.entries()].map(([id]) => id);
  }

  /** The file's design-system definitions (variables, styles, library components), if any. */
  definitions(): NodeId | undefined {
    return this.children(ROOT_ID).find((id) => this.nodes.get(id)?.kind === "definitions");
  }

  /** Top-level frames on a page. */
  /** A top-level frame ("screen"): directly on a page, or directly in a section (Figma; Rust `Doc::is_screen`). */
  isScreen(id: NodeId): boolean {
    const n = this.nodes.get(id);
    if (!n || n.kind !== "frame" || !n.parent) return false;
    const p = this.nodes.get(n.parent)?.kind;
    return p === "page" || p === "section";
  }

  /**
   * A page's screens, remembered until the document changes: UI selectors call this on every
   * render, and a page can hold 100k layers.
   */
  screens(page: NodeId): readonly NodeId[] {
    if (this.screensAt?.revision !== this.revision) this.screensAt = { revision: this.revision, byPage: new Map() };
    let ids = this.screensAt.byPage.get(page);
    if (!ids) this.screensAt.byPage.set(page, (ids = this.topLevelFrames(page)));
    return ids;
  }

  /** Frames on `parent` and, inside its sections (nested too), theirs: in canvas order. */
  private topLevelFrames(parent: NodeId): NodeId[] {
    const out: NodeId[] = [];
    for (const c of this.children(parent)) {
      const kind = this.nodes.get(c)?.kind;
      if (kind === "frame") out.push(c);
      else if (kind === "section") out.push(...this.topLevelFrames(c));
    }
    return out;
  }

  private screensAt?: { revision: number; byPage: Map<NodeId, readonly NodeId[]> };

  ancestors(id: NodeId): NodeId[] {
    const out: NodeId[] = [];
    let p = this.nodes.get(id)?.parent ?? null;
    while (p) {
      out.push(p);
      p = this.nodes.get(p)?.parent ?? null;
    }
    return out;
  }

  pageOf(id: NodeId): NodeId | undefined {
    return [id, ...this.ancestors(id)].find((n) => this.nodes.get(n)?.kind === "page");
  }

  /** Pre-order: the node, then its descendants. */
  subtree(id: NodeId): NodeId[] {
    const out: NodeId[] = [];
    const stack = [id];
    while (stack.length) {
      const n = stack.pop()!;
      if (!this.nodes.has(n)) continue;
      out.push(n);
      const c = this.children(n);
      for (let i = c.length - 1; i >= 0; i--) stack.push(c[i]!);
    }
    return out;
  }

  /**
   * Apply a committed transaction, all or nothing: if an op doesn't fit, it throws and the
   * mirror is left exactly as it was (the caller should resync).
   */
  apply(tx: Transaction, version?: number): ChangeSet {
    const changes: ChangeSet = { created: [], deleted: [], updated: [], reparented: [] };
    const textRevision = this.textRevision;
    const touchedParents = new Set<NodeId>();
    // What each touched entry held before, to restore on failure (O(touched), not O(document)).
    const undo = { nodes: new Map<NodeId, Node | undefined>(), kids: new Map<NodeId, readonly NodeId[] | undefined>() };
    this.journal = undo;
    try {
      this.applyBatch(tx.ops, changes, touchedParents, false);
    } catch (err) {
      this.textRevision = textRevision;
      for (const [id, n] of undo.nodes) {
        if (n) this.nodes.set(id, n);
        else this.nodes.delete(id);
        this.indexComponent(id, n);
      }
      for (const [id, k] of undo.kids) k ? this.kids.set(id, k) : this.kids.delete(id);
      throw err;
    } finally {
      this.journal = null;
    }
    changes.reparented = [...touchedParents];
    this.version = version ?? this.version + 1;
    this.revision += 1;
    return changes;
  }

  /**
   * A copy that can be changed without affecting this mirror, in O(1): it layers its own changes
   * over this mirror (previews of drags and AI drafts copy only what they touch). Untouched nodes
   * and child lists are this mirror's, as they are now — a short-lived view, not a snapshot.
   */
  clone(): DocMirror {
    const copy = Object.create(DocMirror.prototype) as DocMirror;
    copy.nodes = new Layer(this.nodes);
    copy.kids = new Layer(this.kids);
    copy.comps = new Layer(this.comps);
    copy.version = this.version;
    copy.revision = this.revision;
    copy.textRevision = this.textRevision;
    copy.from = { source: this, ops: [] };
    return copy;
  }

  /**
   * On a clone: the mirror it was made from and the ops that make it differ from that (those
   * `applyLenient` applied), so another renderer that shows the source can draw the same on top
   * (a drag over a suggestion). Null on a mirror of the server's document.
   */
  get madeFrom(): { readonly source: DocMirror; readonly ops: readonly Op[] } | null {
    return this.from;
  }

  /**
   * On a clone: the ops that make it differ from the server's document, its source's first (a
   * draft over decided changes), for a renderer that holds that document. Null otherwise.
   */
  get previewOps(): readonly Op[] | null {
    if (!this.from) return null;
    const under = this.from.source.previewOps;
    return under?.length ? [...under, ...this.from.ops] : this.from.ops;
  }

  /**
   * Apply ops that were validated against an *earlier* version of this document (an AI draft,
   * while people keep editing). Ops that no longer fit are skipped and counted, never thrown.
   */
  applyLenient(ops: readonly Op[]): { changes: ChangeSet; failed: number } {
    const changes: ChangeSet = { created: [], deleted: [], updated: [], reparented: [] };
    const touchedParents = new Set<NodeId>();
    const failed = this.applyBatch(ops, changes, touchedParents, true);
    changes.reparented = [...touchedParents];
    this.revision += 1;
    return { changes, failed };
  }

  // Large agent edits often change thousands of siblings. Copy each affected
  // list once, preserving the original for rollback and the source of a preview.
  private pendingKids: Map<NodeId, Set<NodeId>> | null = null;

  private applyBatch(ops: readonly Op[], changes: ChangeSet, touched: Set<NodeId>, lenient: boolean): number {
    if (ops.length >= 32) this.pendingKids = new Map();
    let failed = 0;
    try {
      for (const op of ops) {
        if (lenient && !this.fits(op)) {
          failed++;
          continue;
        }
        this.applyOp(op, changes, touched);
        if (lenient) this.from?.ops.push(op);
      }
      if (this.pendingKids) for (const parent of this.pendingKids.keys()) this.flushChildren(parent);
      return failed;
    } finally {
      this.pendingKids = null;
    }
  }

  private editChildren(parent: NodeId): Set<NodeId> {
    const pending = this.pendingKids!;
    let list = pending.get(parent);
    if (!list) pending.set(parent, list = new Set(this.kids.get(parent)));
    return list;
  }

  private flushChildren(parent: NodeId): void {
    const ids = this.pendingKids!.get(parent)!;
    this.pendingKids!.delete(parent);
    this.putKids(parent, [...ids].sort((a, b) => compareSiblings(this.nodes.get(a)!, this.nodes.get(b)!)));
  }

  /** Whether `op` can apply cleanly now (targets exist, no duplicate ids, no cycles). */
  private fits(op: Op): boolean {
    switch (op.op) {
      case "create":
        return !this.nodes.has(op.node.id) && (!op.node.parent || this.nodes.has(op.node.parent));
      case "delete":
      case "set":
        return this.nodes.has(op.id);
      case "move":
        return this.nodes.has(op.id) && this.nodes.has(op.parent) && op.parent !== op.id && !this.ancestors(op.parent).includes(op.id);
    }
  }

  toDocument({ sortIds = true } = {}): Document {
    const nodes: Record<NodeId, Node> = {};
    const entries = this.nodes.entries();
    const ordered = sortIds ? [...entries].sort((a, b) => compareNodeIds(a[0], b[0])) : entries;
    for (const [id, n] of ordered) nodes[id] = n;
    return { format: "vangogh/0", nodes };
  }

  private applyOp(op: Op, changes: ChangeSet, touched: Set<NodeId>): void {
    switch (op.op) {
      case "create": {
        if (this.nodes.has(op.node.id)) throw new Error(`mirror: ${op.node.id} already exists`);
        this.putNode(op.node.id, op.node);
        if (op.node.parent) this.addChild(op.node.parent, op.node.id, touched);
        changes.created.push(op.node.id);
        return;
      }
      case "delete": {
        const n = this.nodes.get(op.id);
        if (!n) throw new Error(`mirror: ${op.id} does not exist`);
        const ids = this.subtree(op.id);
        if (n.parent) this.removeChild(n.parent, op.id, touched);
        for (const id of ids) {
          this.putNode(id, undefined);
          this.putKids(id, undefined);
          changes.deleted.push(id);
        }
        return;
      }
      case "set": {
        const n = this.nodes.get(op.id);
        if (!n) throw new Error(`mirror: ${op.id} does not exist`);
        const copy = { ...n } as unknown as Record<string, unknown>;
        setPath(copy, op.path, op.value);
        this.putNode(op.id, copy as unknown as Node);
        changes.updated.push(op.id);
        if (op.path === "index" && n.parent) {
          if (this.pendingKids) this.editChildren(n.parent);
          else this.sortChildren(n.parent);
          touched.add(n.parent);
        }
        return;
      }
      case "move": {
        const n = this.nodes.get(op.id);
        if (!n) throw new Error(`mirror: ${op.id} does not exist`);
        if (n.parent) this.removeChild(n.parent, op.id, touched);
        this.putNode(op.id, { ...n, parent: op.parent, index: op.index });
        this.addChild(op.parent, op.id, touched);
        changes.updated.push(op.id);
        return;
      }
    }
  }

  /** Entries' values before the transaction being applied (see `apply`). */
  private journal: { nodes: Map<NodeId, Node | undefined>; kids: Map<NodeId, readonly NodeId[] | undefined> } | null = null;

  private putNode(id: NodeId, n: Node | undefined): void {
    const previous = this.nodes.get(id);
    if (previous?.text !== n?.text) this.textRevision = this.revision + 1;
    if (this.journal && !this.journal.nodes.has(id)) this.journal.nodes.set(id, previous);
    if (n) this.nodes.set(id, n);
    else this.nodes.delete(id);
    this.indexComponent(id, n);
  }

  private indexComponent(id: NodeId, n: Node | undefined): void {
    if (n && isComponentKind(n)) this.comps.set(id, true);
    else if (this.comps.has(id)) this.comps.delete(id);
  }

  private putKids(id: NodeId, k: readonly NodeId[] | undefined): void {
    if (this.journal && !this.journal.kids.has(id)) this.journal.kids.set(id, this.kids.get(id));
    if (k) this.kids.set(id, k);
    else this.kids.delete(id);
  }

  /** Child lists stay sorted: a new child goes in at its place (binary search), not append + sort. */
  private addChild(parent: NodeId, child: NodeId, touched: Set<NodeId>): void {
    if (this.pendingKids) {
      this.editChildren(parent).add(child);
      touched.add(parent);
      return;
    }
    const list = this.children(parent);
    const node = this.nodes.get(child)!;
    let lo = 0;
    let hi = list.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (compareSiblings(this.nodes.get(list[mid]!)!, node) < 0) lo = mid + 1;
      else hi = mid;
    }
    this.putKids(parent, [...list.slice(0, lo), child, ...list.slice(lo)]);
    touched.add(parent);
  }

  private removeChild(parent: NodeId, child: NodeId, touched: Set<NodeId>): void {
    if (this.pendingKids) this.editChildren(parent).delete(child);
    else this.putKids(parent, this.children(parent).filter((c) => c !== child));
    touched.add(parent);
  }

  private sortChildren(parent: NodeId): void {
    const list = this.kids.get(parent);
    if (!list) return;
    this.putKids(
      parent,
      [...list].sort((a, b) => compareSiblings(this.nodes.get(a)!, this.nodes.get(b)!)),
    );
  }

  private rebuildChildren(): void {
    const kids = new Map<NodeId, NodeId[]>();
    for (const n of this.nodes.values()) {
      if (!n.parent) continue;
      const list = kids.get(n.parent) ?? [];
      list.push(n.id);
      kids.set(n.parent, list);
    }
    for (const [p, list] of kids) {
      list.sort((a, b) => compareSiblings(this.nodes.get(a)!, this.nodes.get(b)!));
      this.kids.set(p, list);
    }
  }
}
