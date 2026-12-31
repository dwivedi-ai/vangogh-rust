import { addedRoots, type DraftPreview, type NodeId, type RunState } from "@vangogh/engine";
import type { SceneDoc } from "../doc/geometry";

/*
 * What the layer tree can honestly say about AI work (Atelier 445:1, 457:74): how many changes wait
 * for review inside each top-level layer, and which layers a running run's latest step touched.
 * Runs carry no per-layer permission request, so the tree shows none.
 */

/** The page-level layer that contains `id` (itself when it is top-level), or null when it is not on `page`. */
export function topLevelOf(doc: SceneDoc, page: NodeId, id: NodeId): NodeId | null {
  let at: NodeId | null | undefined = id;
  while (at) {
    const parent: NodeId | null | undefined = doc.get(at)?.parent;
    if (parent === page) return at;
    at = parent;
  }
  return null;
}

/**
 * Pending changes per top-level layer on `page`, counted as Review counts them: each new layer
 * tree, changed layer and removed layer tree inside it. New layers are found in the After view,
 * removed ones in the edited document.
 */
export function pendingByTopLevel(preview: DraftPreview, edited: SceneDoc, page: NodeId): Map<NodeId, number> {
  const counts = new Map<NodeId, number>();
  const count = (doc: SceneDoc, ids: Iterable<NodeId>) => {
    for (const id of ids) {
      const top = topLevelOf(doc, page, id);
      if (top) counts.set(top, (counts.get(top) ?? 0) + 1);
    }
  };
  count(preview.doc, [...addedRoots(preview), ...preview.changed]);
  count(edited, preview.removed);
  return counts;
}

/** The layers the latest tool call of a running run changed. */
function workingOn(run: RunState): readonly NodeId[] {
  for (let i = run.events.length - 1; i >= 0; i--) {
    const e = run.events[i]!;
    if (e.kind === "tool" && e.changed.length) return e.changed;
  }
  return [];
}

/** Layers being edited right now, across every running run. */
export function editingLayers(runs: readonly RunState[]): ReadonlySet<NodeId> {
  const out = new Set<NodeId>();
  for (const r of runs) for (const id of workingOn(r)) out.add(id);
  return out;
}

export const changesLabel = (n: number) => `${n} ${n === 1 ? "change" : "changes"}`;
