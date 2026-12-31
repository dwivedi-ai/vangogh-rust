import { ROOT_ID, type DocMirror, type EnabledLibrary, type ItemUpdate, type LibraryUpdates, type Node, type NodeId } from "@vangogh/engine";

/*
 * Libraries in the open file (D31; Figma § 11): which libraries it enabled, the copies it keeps of
 * library items (each tagged `library {fileKey, key, version}` under Definitions), which updates
 * concern the current page or a selected instance. Pure, tested in model.test.ts.
 */

/** The libraries the file enabled (Libraries ▸ Add to file). */
export function enabledLibraries(doc: DocMirror): readonly EnabledLibrary[] {
  return doc.get(ROOT_ID)?.document?.libraries ?? NONE;
}
const NONE: readonly EnabledLibrary[] = [];

const itemKey = (file: string, key: string) => `${file}\n${key}`;

/** Every library item the file has a copy of (not collections), by file and key: one walk of Definitions. */
function copiesByItem(doc: DocMirror): Map<string, NodeId> {
  const out = new Map<string, NodeId>();
  const defs = doc.definitions();
  if (!defs) return out;
  for (const id of doc.subtree(defs)) {
    const l = doc.get(id)?.library;
    if (l && doc.get(id)!.kind !== "variableCollection" && !out.has(itemKey(l.fileKey, l.key))) out.set(itemKey(l.fileKey, l.key), id);
  }
  return out;
}

/** The file's copy of library item `key` of library `file` (a set, main, variable or style), if it has one. */
export function copyOf(doc: DocMirror, file: string, key: string): Node | undefined {
  const defs = doc.definitions();
  if (!defs) return undefined;
  for (const id of doc.subtree(defs)) {
    const n = doc.get(id);
    if (n?.library?.fileKey === file && n.library.key === key && n.kind !== "variableCollection") return n;
  }
  return undefined;
}

/** The library item an instance's main is (its set, for a variant): `{file, key}`, or null for a local main. */
function libraryItemOf(doc: DocMirror, instance: NodeId): { file: string; key: string; node: NodeId } | null {
  const main = doc.get(instance)?.instance?.componentId;
  const m = main ? doc.get(main) : undefined;
  if (!m?.library) return null;
  const parent = m.parent ? doc.get(m.parent) : undefined;
  const item = parent?.kind === "componentSet" && parent.library ? parent : m;
  return { file: item.library!.fileKey, key: item.library!.key, node: item.id };
}

/** The update that concerns instance `id`'s main, if a newer version changed it. */
export function updateForInstance(doc: DocMirror, id: NodeId, updates: readonly LibraryUpdates[]): { library: LibraryUpdates; item: ItemUpdate } | null {
  const it = libraryItemOf(doc, id);
  if (!it) return null;
  for (const library of updates) {
    if (library.file !== it.file) continue;
    const item = library.items.find((i) => i.key === it.key && i.change === "changed");
    if (item) return { library, item };
  }
  return null;
}

/**
 * Which updates concern page `page`: items whose copy (or a part of it: a set's variants) the
 * page's layers use directly — instances of it, variables bound, styles applied. One walk of the page.
 */
export function updatesOnPage(doc: DocMirror, page: NodeId, updates: readonly LibraryUpdates[]): LibraryUpdates[] {
  if (!updates.length) return [];
  const copies = copiesByItem(doc);
  const used = new Set<NodeId>();
  for (const id of doc.subtree(page)) {
    const n = doc.get(id);
    if (!n) continue;
    if (n.instance) used.add(n.instance.componentId);
    for (const v of Object.values(n.boundVariables ?? {})) used.add(v);
    for (const s of Object.values(n.styles ?? {})) if (s) used.add(s);
  }
  const out: LibraryUpdates[] = [];
  for (const library of updates) {
    const items = library.items.filter((i) => {
      const copy = copies.get(itemKey(library.file, i.key));
      return !!copy && doc.subtree(copy).some((d) => used.has(d));
    });
    if (items.length) out.push({ ...library, items });
  }
  return out;
}

/** The changed items (what Update can take; removed ones stay as the file's own copies). */
export function changedCount(updates: readonly LibraryUpdates[]): number {
  return updates.reduce((n, l) => n + l.items.filter((i) => i.change === "changed").length, 0);
}

/** Where each layer of the page uses the copy `copy` (instances of it or its variants; layers bound to or styled with it), in layer order. */
export function usesOf(doc: DocMirror, page: NodeId, copy: NodeId): NodeId[] {
  const parts = new Set(doc.subtree(copy));
  return doc.subtree(page).filter((id) => {
    const n = doc.get(id);
    if (!n || n.instanceSource) return false;
    if (n.instance && parts.has(n.instance.componentId)) return true;
    return Object.values(n.boundVariables ?? {}).some((v) => parts.has(v)) || Object.values(n.styles ?? {}).some((s) => !!s && parts.has(s));
  });
}

/**
 * Components the file copied in from other files (a paste; a library that isn't enabled, or is
 * no longer published): Definitions' sets and mains tagged with another file, by that file.
 * `skip`: libraries whose section lists their items already.
 */
export function copiedComponents(doc: DocMirror, skip: ReadonlySet<string>): Map<string, Node[]> {
  const out = new Map<string, Node[]>();
  const defs = doc.definitions();
  if (!defs) return out;
  for (const id of doc.children(defs)) {
    const n = doc.get(id);
    if (!n?.library || (n.kind !== "component" && n.kind !== "componentSet") || skip.has(n.library.fileKey)) continue;
    out.set(n.library.fileKey, [...(out.get(n.library.fileKey) ?? []), n]);
  }
  for (const list of out.values()) list.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
  return out;
}

/**
 * The variant of the set copy `set` a review pictures (a whole set is a wall of variants, too small
 * to compare): the one the selected instance shows, else the first one page `page` uses, else the
 * default — the top-left variant (Figma's: instances start from it).
 */
export function reviewVariant(doc: DocMirror, set: NodeId, page: NodeId | null, selection: readonly NodeId[]): Node | undefined {
  const variants = doc.children(set).map((id) => doc.get(id)).filter((n): n is Node => n?.kind === "component");
  const ids = new Set(variants.map((v) => v.id));
  const shown = (id: NodeId) => {
    const main = doc.get(id)?.instance?.componentId;
    return main && ids.has(main) ? doc.get(main) : undefined;
  };
  for (const id of selection) {
    const v = shown(id);
    if (v) return v;
  }
  if (page) {
    for (const id of doc.subtree(page)) {
      const v = shown(id);
      if (v) return v;
    }
  }
  return [...variants].sort((a, b) => a.transform.f - b.transform.f || a.transform.e - b.transform.e)[0];
}
