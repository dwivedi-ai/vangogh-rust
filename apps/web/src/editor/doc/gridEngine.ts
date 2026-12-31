import type { NodeId } from "@vangogh/engine";
import type { GridGeometry } from "./grid";
import type { Overrides, SceneDoc } from "./geometry";
import { chainRoot, previewLayout } from "./layoutTree";

/*
 * The grid geometry of a frame from the browser build of the layout pass (`gridGeometry` in
 * `crates/vangogh-layout-web`, loaded with the relayout module): exactly the tracks and cells the
 * server's layout used. Null without the module (`pnpm build:layout`) or for non-grid frames.
 */

/** Grid frame `id`'s geometry JSON, laid out in the chain from `root` with `explicit` applied. */
type GridFn = (doc: SceneDoc, root: NodeId, explicit: Overrides, id: NodeId) => string;

let engine: GridFn | null = null;

/** Installed by `installRelayout` once the layout module has loaded. */
export function setGridEngine(fn: GridFn | null) {
  engine = fn;
}

const cache = new WeakMap<object, Map<string, GridGeometry | null>>();

/** Frame `id`'s grid geometry with `explicit` preview changes applied (memoized per doc version and overrides). */
export function gridGeometryOf(doc: SceneDoc, id: NodeId, explicit: Overrides = {}, version = 0): GridGeometry | null {
  if (!engine || previewLayout(doc, id, explicit)?.mode !== "grid") return null;
  let byKey = cache.get(explicit);
  if (!byKey) cache.set(explicit, (byKey = new Map()));
  const key = `${version}:${id}`;
  if (byKey.has(key)) return byKey.get(key)!;
  const root = chainRoot(doc, id, (k) => !!previewLayout(doc, k, explicit)) ?? id;
  let g: GridGeometry | null = null;
  try {
    g = JSON.parse(engine(doc, root, explicit, id)) as GridGeometry | null;
  } catch (e) {
    console.warn("[vangogh] grid geometry:", e instanceof Error ? e.message : e);
  }
  if (byKey.size > 32) byKey.clear();
  byKey.set(key, g);
  return g;
}
