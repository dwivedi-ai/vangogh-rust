import { boundsOf, multiply, type Affine, type ChangeSet, type DocMirror, type NodeId, type Rect } from "@vangogh/engine";
import { frameLike } from "./kinds";
import { paintChildren, worldTransform, type Point, type SceneDoc } from "./geometry";
import { isVisibleMask, masksOf } from "./masks";
import { activeSession, docSnapshot } from "./useFileSync";

/*
 * The spatial index for hit testing (docs/14: ≤ 1 ms; decision D17: hit testing stays in TS, for
 * both renderers). Per container: where each child could be hit — its box, a line's or vector's
 * stroke reach, and for containers that don't clip, everything inside them — in page space,
 * bucketed in a uniform grid, plus the mask that applies to each child. Built lazily per
 * container and kept up to date from the document's change sets (P1.2.1): an edit re-measures the
 * layers it touched in the containers that hold them, so the first hit test after editing one layer
 * of a 100k-layer page doesn't rebuild the page's index. Documents without change sets (previews,
 * test fakes) are indexed per revision, or per call.
 */

interface ChildIndex {
  readonly kids: readonly NodeId[];
  /** The visible mask that applies to each child (null when none). */
  readonly masks: readonly (NodeId | null)[];
  /** Child indexes whose reach may contain `p` (within `tol`), topmost first. */
  candidates(p: Point, tol: number): number[];
}

const unionRect = (a: Rect | null, b: Rect | null): Rect | null => {
  if (!a || !b) return a ?? b;
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  return { x, y, w: Math.max(a.x + a.w, b.x + b.w) - x, h: Math.max(a.y + a.h, b.y + b.h) - y };
};

const clips = (doc: SceneDoc, id: NodeId) => {
  const n = doc.get(id);
  return frameLike(n) && !!n?.clipsContent;
};

/** Where a layer (and what it contains) can be hit, in page space; null when it can't be (hidden, locked). */
function reach(doc: SceneDoc, id: NodeId, parentWorld: Affine): Rect | null {
  const n = doc.get(id);
  if (!n || !n.visible || n.locked) return null;
  const m = multiply(parentWorld, n.transform);
  // Lines are hit on their stroke, vectors on their visible strokes too (see `hitNode`).
  const pad = n.kind === "line" || (n.kind === "vector" && n.strokes.some((p) => p.visible)) ? n.strokeWeight / 2 : 0;
  let r: Rect | null = boundsOf(multiply(m, { a: 1, b: 0, c: 0, d: 1, e: -pad, f: -pad }), n.size.w + pad * 2, n.size.h + pad * 2);
  if (clips(doc, id)) return r;
  for (const k of doc.children(id)) r = unionRect(r, reach(doc, k, m));
  return r;
}

const near = (r: Rect, p: Point, tol: number) => p.x >= r.x - tol && p.x <= r.x + r.w + tol && p.y >= r.y - tol && p.y <= r.y + r.h + tol;

class Index implements ChildIndex {
  /** Source identity detects a relist even when paint order needs a reversed copy. */
  private readonly source: readonly NodeId[];
  readonly kids: readonly NodeId[];
  masks: readonly (NodeId | null)[] = [];
  /** The children that are masks of others. */
  private maskIds = new Set<NodeId>();
  private readonly reaches: (Rect | null)[];
  private readonly at = new Map<NodeId, number>();
  /** The grid's frame (fixed when built: reaches outside it go to the edge cells) and the reaches' union. */
  private readonly frame: Rect;
  private extent: Rect | null;
  private readonly side: number;
  private readonly cells: number[][];

  constructor(
    private readonly doc: SceneDoc,
    private readonly parent: NodeId,
  ) {
    this.source = doc.children(parent);
    this.kids = paintChildren(doc, parent);
    const world = worldTransform(doc, parent);
    this.reaches = this.kids.map((k) => reach(doc, k, world));
    this.kids.forEach((k, i) => this.at.set(k, i));
    this.extent = this.reaches.reduce<Rect | null>(unionRect, null);
    this.frame = this.extent ?? { x: 0, y: 0, w: 0, h: 0 };
    this.setMasks();
    // About one cell per child (at most 256 a side), so a cell holds a handful of them.
    this.side = Math.min(256, Math.max(1, Math.ceil(Math.sqrt(this.kids.length))));
    this.cells = Array.from({ length: this.side * this.side }, () => []);
    // Topmost first, so a cell's list is already in hit order.
    for (let i = this.kids.length - 1; i >= 0; i--) this.forCells(this.reaches[i], (c) => c.push(i));
  }

  private setMasks(): void {
    this.masks = masksOf(this.doc, this.kids);
    this.maskIds = new Set(this.masks.filter((m): m is NodeId => m !== null));
  }

  private col(x: number): number {
    const cw = this.frame.w / this.side || 1;
    return Math.min(this.side - 1, Math.max(0, Math.floor((x - this.frame.x) / cw)));
  }

  private row(y: number): number {
    const ch = this.frame.h / this.side || 1;
    return Math.min(this.side - 1, Math.max(0, Math.floor((y - this.frame.y) / ch)));
  }

  private forCells(r: Rect | null | undefined, f: (cell: number[]) => void): void {
    if (!r) return;
    for (let cy = this.row(r.y); cy <= this.row(r.y + r.h); cy++) for (let cx = this.col(r.x); cx <= this.col(r.x + r.w); cx++) f(this.cells[cy * this.side + cx]!);
  }

  candidates(p: Point, tol: number): number[] {
    if (!this.extent || !near(this.extent, p, tol)) return [];
    const [c0, c1, r0, r1] = [this.col(p.x - tol), this.col(p.x + tol), this.row(p.y - tol), this.row(p.y + tol)];
    if (c0 === c1 && r0 === r1) return this.cells[r0 * this.side + c0]!.filter((i) => near(this.reaches[i]!, p, tol));
    const seen = new Set<number>();
    for (let cy = r0; cy <= r1; cy++) for (let cx = c0; cx <= c1; cx++) for (const i of this.cells[cy * this.side + cx]!) if (near(this.reaches[i]!, p, tol)) seen.add(i);
    return [...seen].sort((a, b) => b - a);
  }

  /** Re-measure child `id` (it or what it holds changed). False when it isn't a child here. */
  remeasure(id: NodeId): boolean {
    const i = this.at.get(id);
    if (i === undefined || this.doc.children(this.parent) !== this.source) return false;
    this.forCells(this.reaches[i], (c) => c.splice(c.indexOf(i), 1));
    const r = reach(this.doc, id, worldTransform(this.doc, this.parent));
    this.reaches[i] = r;
    // Keep each cell topmost first.
    this.forCells(r, (c) => {
      let at = 0;
      while (at < c.length && c[at]! > i) at++;
      c.splice(at, 0, i);
    });
    this.extent = unionRect(this.extent, r);
    // Masks depend on which children are visible masks: only a mask's change moves them.
    if (isVisibleMask(this.doc, id) || this.maskIds.has(id)) this.setMasks();
    return true;
  }
}

interface Cache {
  revision: number;
  byParent: Map<NodeId, Index>;
}

const caches = new WeakMap<SceneDoc, Cache>();
/** Change sets of live documents, by the revision they produced (the last few). */
const logs = new WeakMap<SceneDoc, Map<number, ChangeSet>>();
const KEEP = 64;

/**
 * Note what a transaction changed in `doc` (its `revision` is the one the change produced): the
 * index then re-measures what changed instead of rebuilding. The open file's changes are noted
 * automatically.
 */
export function noteChanges(doc: DocMirror, changes: ChangeSet): void {
  let log = logs.get(doc);
  if (!log) logs.set(doc, (log = new Map()));
  log.set(doc.revision, changes);
  log.delete(doc.revision - KEEP);
}

let tracked: unknown = null;
let untrack: (() => void) | null = null;

/** Follow the open file's change sets (once per session). */
function track(): void {
  const s = activeSession();
  if (!s || s === tracked) return;
  untrack?.();
  tracked = s;
  untrack = s.onSyncEvent((e) => {
    const doc = docSnapshot().doc;
    if (e.type === "applied" && doc) noteChanges(doc, e.changes);
  });
}

const ancestorsOrSelf = function* (doc: SceneDoc, id: NodeId) {
  for (let n = doc.get(id); n; n = n.parent ? doc.get(n.parent) : undefined) yield n.id;
};

/** Bring a cache from its revision to the document's, from the noted change sets; false if it can't. */
function patch(doc: SceneDoc, cache: Cache, revision: number): boolean {
  const log = logs.get(doc);
  const sets: ChangeSet[] = [];
  for (let r = cache.revision + 1; r <= revision; r++) {
    const c = log?.get(r);
    if (!c) return false;
    sets.push(c);
  }
  const relisted = new Set(sets.flatMap((c) => [...c.reparented, ...c.deleted]));
  const touched = new Set(sets.flatMap((c) => [...c.updated, ...c.created, ...c.deleted]));
  // Rebuilt on next use: containers whose children changed, gone, or inside a changed layer (their
  // page-space reaches moved with it).
  for (const p of [...cache.byParent.keys()]) {
    if (relisted.has(p) || !doc.get(p) || [...ancestorsOrSelf(doc, p)].some((a) => touched.has(a))) cache.byParent.delete(p);
  }
  // Re-measured: each changed layer in its container, and up through containers that don't clip.
  for (const id of new Set(sets.flatMap((c) => c.updated))) {
    for (let child: NodeId | null | undefined = id; child; ) {
      const parent: NodeId | null | undefined = doc.get(child)?.parent;
      const index = parent ? cache.byParent.get(parent) : undefined;
      if (index && !index.remeasure(child)) cache.byParent.delete(parent!);
      if (!parent || clips(doc, parent)) break;
      child = parent;
    }
  }
  cache.revision = revision;
  return true;
}

/** The index of a container's children, kept up to date as the document changes. */
export function childIndex(doc: SceneDoc, parent: NodeId): ChildIndex {
  const revision = (doc as { revision?: unknown }).revision;
  if (typeof revision !== "number") return new Index(doc, parent);
  track();
  let cache = caches.get(doc);
  if (!cache || (cache.revision !== revision && !patch(doc, cache, revision))) {
    cache = { revision, byParent: new Map() };
    caches.set(doc, cache);
  }
  let index = cache.byParent.get(parent);
  if (!index) {
    index = new Index(doc, parent);
    cache.byParent.set(parent, index);
  }
  return index;
}
