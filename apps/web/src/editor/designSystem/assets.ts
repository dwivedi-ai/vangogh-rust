import type { DocMirror, Node, NodeId } from "@vangogh/engine";
import type { Command } from "../doc/commands";
import { toLocal, type Point, type SceneDoc } from "../doc/geometry";
import { creationSlot } from "../doc/reorder";
import { containerAt, hitTest } from "../doc/selection";

/*
 * The Assets panel's model (Figma § 10, ⌥2): the file's components as assets — a component set is
 * one asset (it inserts its default, top-left variant), a main outside a set is one — in folders
 * that mirror where they live, page ▸ top-level frame or section (pages A–Z, then layer order).
 * And what dropping one on the canvas does. Pure, tested in assets.test.ts.
 */

export interface Asset {
  /** The main component, or the component set. */
  id: NodeId;
  name: string;
  description: string;
  /** Variants (a set's), for the fly-out's choice. */
  variants: number;
  /** What search matches: its name and its variants'. */
  names: string[];
  /** Hidden when publishing (Hide when publishing, or a name starting with `.` or `_`). */
  hidden?: boolean;
}

export interface AssetFolder {
  /** "Page" or "Page / Frame". */
  path: string;
  assets: Asset[];
}

/** Whether a main or set is kept out of its file's library (the core's rule: `library::items`). */
const hiddenFromPublishing = (n: Node): boolean => !!n.component?.hiddenFromPublishing || /^\s*[._]/.test(n.name);

const asset = (n: Node, variants: number, names: string[]): Asset => ({
  id: n.id,
  name: n.name,
  description: n.component?.description ?? "",
  variants,
  names,
  ...(hiddenFromPublishing(n) ? { hidden: true } : {}),
});

/** Where a library item lived in its file: "Page" or "Page / Frame" ("" when unknown). */
const libraryFolderPath = (i: { page?: string | null; frame?: string | null }): string => [i.page, i.frame].filter(Boolean).join(" / ");

/**
 * A library's items in folders as in its file (Figma § 10: file ▸ page ▸ frame): pages A–Z, the
 * items in the library's order within each. Items without a place come first.
 */
export function libraryFolders<T extends { page?: string | null; frame?: string | null }>(items: readonly T[]): { path: string; items: T[] }[] {
  const by = new Map<string, T[]>();
  for (const i of items) {
    const path = libraryFolderPath(i);
    by.set(path, [...(by.get(path) ?? []), i]);
  }
  return [...by]
    .sort(([a], [b]) => (a === "" ? -1 : b === "" ? 1 : a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" })))
    .map(([path, list]) => ({ path, items: list }));
}

/** The file's assets by folder (memoized per document revision); `query` keeps those whose name (or a variant's, or the folder) matches. */
export function assetFolders(doc: DocMirror, query = ""): AssetFolder[] {
  const all = allFolders(doc);
  const q = query.trim().toLowerCase();
  if (!q) return all;
  const out: AssetFolder[] = [];
  for (const f of all) {
    const inFolder = f.path.toLowerCase().includes(q);
    const assets = inFolder ? f.assets : f.assets.filter((a) => a.names.some((n) => n.toLowerCase().includes(q)));
    if (assets.length) out.push({ path: f.path, assets });
  }
  return out;
}

const cache = new WeakMap<DocMirror, { revision: number; folders: AssetFolder[] }>();

/**
 * Every asset, from the mirror's index of mains and sets (no walk of the document): its folder is
 * its page and the top-level frame or section it is in; mains inside instances, inside other mains
 * and in Definitions (copies from other files) aren't the file's own assets. Pages A–Z, then layer order.
 */
function allFolders(doc: DocMirror): AssetFolder[] {
  const hit = cache.get(doc);
  if (hit?.revision === doc.revision) return hit.folders;
  const found: { asset: Asset; path: string; order: (string | number)[] }[] = [];
  for (const id of doc.componentIds()) {
    const n = doc.get(id)!;
    const parent = n.parent ? doc.get(n.parent) : undefined;
    if (n.instanceSource || (n.kind === "component" && parent?.kind === "componentSet")) continue;
    const chain = [id, ...doc.ancestors(id)].reverse(); // the document, the page, … the asset
    const page = chain[1] ? doc.get(chain[1]) : undefined;
    if (page?.kind !== "page") continue;
    if (chain.slice(2, -1).some((a) => ["instance", "component", "componentSet"].includes(doc.get(a)?.kind ?? ""))) continue;
    const top = chain.length > 3 ? doc.get(chain[2]!) : undefined;
    const path = top && (top.kind === "frame" || top.kind === "section") ? `${page.name} / ${top.name}` : page.name;
    const order: (string | number)[] = [page.name.toLowerCase(), page.id];
    for (let i = 2; i < chain.length; i++) order.push(doc.children(chain[i - 1]!).indexOf(chain[i]!));
    let a: Asset;
    if (n.kind === "componentSet") {
      const vs = doc.children(id).map((v) => doc.get(v)).filter((v): v is Node => v?.kind === "component");
      a = asset(n, vs.length, [n.name, ...vs.map((v) => v.name)]);
    } else a = asset(n, 0, [n.name]);
    found.push({ asset: a, path, order });
  }
  const cmp = (x: (string | number)[], y: (string | number)[]) => {
    for (let i = 0; i < Math.min(x.length, y.length); i++) {
      const [a, b] = [x[i]!, y[i]!];
      if (a === b) continue;
      if (typeof a === "string" && typeof b === "string") return a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" }) || (a < b ? -1 : 1);
      return (a as number) - (b as number);
    }
    return x.length - y.length;
  };
  found.sort((x, y) => cmp(x.order, y.order));
  const folders = new Map<string, Asset[]>();
  for (const f of found) folders.set(f.path, [...(folders.get(f.path) ?? []), f.asset]);
  const out = [...folders].map(([path, assets]) => ({ path, assets }));
  cache.set(doc, { revision: doc.revision, folders: out });
  return out;
}

/** Same folders and assets (by content): what keeps the Assets panel from re-rendering on unrelated edits. */
export function sameFolders(a: readonly AssetFolder[], b: readonly AssetFolder[]): boolean {
  return (
    a.length === b.length &&
    a.every((f, i) => {
      const g = b[i]!;
      return f.path === g.path && f.assets.length === g.assets.length && f.assets.every((x, j) => sameAsset(x, g.assets[j]!));
    })
  );
}

const sameAsset = (x: Asset, y: Asset) =>
  x.id === y.id && x.name === y.name && x.description === y.description && x.variants === y.variants && !!x.hidden === !!y.hidden && x.names.join("\n") === y.names.join("\n");

/** What an asset drop does, and where it shows while dragging. */
interface AssetDrop {
  command: Command;
  /** The layer it goes into or swaps (outlined while dragging); null on the page. */
  target: NodeId | null;
  /** Where in an auto-layout flow (the blue line). */
  line: { x1: number; y1: number; x2: number; y2: number } | null;
}

/**
 * What dropping asset `component` (its size `size`) at page point `p` does: an instance in the
 * frame under the pointer (one it fits in; Figma C1), in an auto-layout flow at the place under
 * the pointer (C6), else centred on the pointer; with ⌥ over an instance, a swap that keeps text
 * overrides only (Figma § 4). Null when there is nowhere to put it. `doc` is what it can go into;
 * `drawn` what the pointer is over, when the canvas draws more (doc/scene.ts): a swap's target is
 * the instance drawn there.
 */
export function assetDrop(doc: SceneDoc, pageId: NodeId, component: NodeId, size: { w: number; h: number }, p: Point, swap: boolean, drawn: SceneDoc = doc): AssetDrop | null {
  if (swap) {
    const path = hitTest(drawn, pageId, p) ?? [];
    // The innermost instance placed by hand under the pointer (not a copy inside another one).
    const target = [...path].reverse().find((id) => drawn.get(id)?.kind === "instance" && !drawn.get(id)?.instanceSource);
    if (target) return { command: { command: "instance.swap", args: { id: target, component, carry: "textOnly" } }, target, line: null };
  }
  const parent = containerAt(doc, pageId, p, undefined, undefined, { w: size.w, h: size.h });
  const target = parent === pageId ? null : parent;
  const slot = creationSlot(doc, parent, p);
  if (slot) return { command: { command: "instance.create", args: { component, parent, position: slot.position } }, target, line: slot.line };
  const local = parent === pageId ? p : toLocal(doc, parent, p);
  if (!local) return null;
  return { command: { command: "instance.create", args: { component, parent, x: Math.round(local.x - size.w / 2), y: Math.round(local.y - size.h / 2) } }, target, line: null };
}

/** The main an asset inserts: a set's default (top-left) variant, else the main itself — what its size is. */
export function insertedMain(doc: DocMirror, id: NodeId): Node | undefined {
  const n = doc.get(id);
  if (n?.kind !== "componentSet") return n;
  const vs = doc.children(id).map((v) => doc.get(v)).filter((v): v is Node => v?.kind === "component");
  return vs.sort((a, b) => a.transform.f - b.transform.f || a.transform.e - b.transform.e)[0];
}
