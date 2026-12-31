import type { DocMirror, NodeId } from "@vangogh/engine";
import { chainRoot, changedNodes, previewLayout, subtreeNodes } from "./layoutTree";
import type { NodeOverride, Overrides, SceneDoc } from "./geometry";
import { setGridEngine } from "./gridEngine";
import { setRelayout, type Reorder } from "./preview";

/*
 * Live auto layout for previews (TODO P4.4; decision D15). The server lays out every transaction;
 * while a gesture previews uncommitted changes, the browser runs the same pass — Rust's
 * `vangogh_doc::layout`, compiled to `apps/web/public/layout/` by `pnpm build:layout` — on the
 * affected auto-layout chains, so siblings, fills and hugging frames move live and land where the
 * commit puts them. Text keeps its stored size during previews. Without the module (not built)
 * previews simply don't re-lay out.
 */

/** A chain's subtree kept in the layout module (`Subtree` in crates/vangogh-layout-web). */
export interface Subtree {
  relayout(changed: string, dirty: string): string;
  gridGeometry(changed: string, id: string): string;
  free(): void;
}

/** A kept chain and the layers it holds. */
export interface Kept {
  tree: Subtree;
  ids: ReadonlySet<NodeId>;
}

/** Chains kept at once: a gesture lays out one or two; past this they all go. */
const MAX_KEPT = 8;

/**
 * Documents' chains, kept in the layout module: each is sent once per document revision, then a
 * preview sends only the layers it changes. (Sending a big screen on every pointer move cost
 * about 20 ms a move.) Documents are held weakly: one that is dropped keeps nothing alive.
 */
export class KeptChains {
  /** Per document: its revision when its chains were kept, and the chains by root. */
  private byDoc = new WeakMap<SceneDoc, { revision: number | undefined; chains: Map<NodeId, Kept | null> }>();
  /** Every chain kept, to free them. */
  private all = new Set<Kept>();

  constructor(private readonly make: (nodes: string) => Subtree) {}

  /** The chain from `root` as `doc` has it now (null past `MAX_SUBTREE` layers). */
  get(doc: SceneDoc, root: NodeId): Kept | null {
    let entry = this.byDoc.get(doc);
    if (entry && entry.revision !== doc.revision) {
      for (const k of entry.chains.values()) if (k) this.free(k);
      entry = undefined;
    }
    if (!entry) this.byDoc.set(doc, (entry = { revision: doc.revision, chains: new Map() }));
    let kept = entry.chains.get(root);
    if (kept === undefined) {
      if (this.all.size >= MAX_KEPT) {
        this.clear();
        return this.get(doc, root);
      }
      const nodes = subtreeNodes(doc, root);
      kept = nodes ? { tree: this.make(JSON.stringify(nodes)), ids: new Set(nodes.map((n) => n.id)) } : null;
      if (kept) this.all.add(kept);
      entry.chains.set(root, kept);
    }
    return kept;
  }

  /** Free every kept chain. */
  clear() {
    for (const k of this.all) k.tree.free();
    this.all.clear();
    this.byDoc = new WeakMap();
  }

  private free(k: Kept) {
    k.tree.free();
    this.all.delete(k);
  }
}

/** Layout overrides for the preview (`relayout`'s ops as transform/size per layer). */
export function relayoutWith(chains: KeptChains, doc: DocMirror, explicit: Overrides, order: Reorder | null): Overrides {
  const isAl = (id: NodeId) => !!previewLayout(doc, id, explicit);
  const dirty = [...Object.keys(explicit), ...(order ? [order.parent] : [])].filter((id) => doc.get(id));
  const roots = new Set<NodeId>();
  for (const id of dirty) {
    const r = chainRoot(doc, id, isAl);
    if (r) roots.add(r);
  }
  // Drop roots nested in other roots (laid out with them).
  const top = [...roots].filter((r) => {
    for (let p = doc.get(r)?.parent; p; p = doc.get(p)?.parent) if (roots.has(p)) return false;
    return true;
  });
  const out: Record<NodeId, NodeOverride> = {};
  for (const root of top) {
    const kept = chains.get(doc, root);
    if (!kept) continue;
    const changed = changedNodes(doc, kept.ids, explicit, order);
    const ops = JSON.parse(kept.tree.relayout(JSON.stringify(changed), JSON.stringify(dirty.filter((id) => kept.ids.has(id))))) as {
      op: string;
      id: NodeId;
      path: string;
      value: unknown;
    }[];
    for (const op of ops) {
      if (op.op !== "set" || (op.path !== "transform" && op.path !== "size")) continue;
      out[op.id] = { ...out[op.id], [op.path]: op.value } as NodeOverride;
    }
  }
  return out;
}

let loading: Promise<void> | null = null;

/** Load the layout module once and install it in the preview store. */
export function installRelayout(getDoc: () => DocMirror | null): Promise<void> {
  if (loading) return loading;
  // An absolute URL, so Vite serves the public file as-is instead of transforming it.
  const url = new URL(`${import.meta.env.BASE_URL}layout/vangogh_layout.js`, window.location.href).href;
  loading = (async () => {
    try {
      const mod = (await import(/* @vite-ignore */ url)) as { default: () => Promise<unknown>; Subtree: new (nodes: string) => Subtree };
      await mod.default();
      const chains = new KeptChains((nodes) => new mod.Subtree(nodes));
      // Grid track handles read the same pass's geometry (P4.4a).
      setGridEngine((doc, root, explicit, id) => {
        const kept = chains.get(doc, root);
        return kept ? kept.tree.gridGeometry(JSON.stringify(changedNodes(doc, kept.ids, explicit, null)), JSON.stringify(id)) : "null";
      });
      setRelayout((explicit, order) => {
        const doc = getDoc();
        return doc ? relayoutWith(chains, doc, explicit, order) : {};
      });
    } catch (e) {
      console.info("[vangogh] live auto layout previews are off (run `pnpm build:layout`):", e instanceof Error ? e.message : e);
    }
  })();
  return loading;
}
