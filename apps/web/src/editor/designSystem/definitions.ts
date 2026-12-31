import type { DocMirror, Node, NodeId } from "@vangogh/engine";

/*
 * What copied layers need from their file's design system when they are pasted into another
 * file (P5 5.8, D31): the mains of their instances (each with its whole set), the variables they
 * bind (with collection and aliases), their styles (and what those bind), the collections whose
 * mode they choose, swap targets. The clipboard carries them, computed when the copy is made —
 * the copy event is synchronous, and a cut deletes the layers right after — and `node.paste`'s
 * `from.definitions` copies in what the target lacks. Mirrors `vangogh_doc::Doc::definitions_closure`
 * (same order: collections, variables, styles, then component sets and mains, parents first;
 * definitions among the copied layers left out); definitions.test.ts checks it on the same cases.
 */

/**
 * The definitions node `n` refers to directly, as roots of what to copy (a variant → its set) —
 * missing ones too (a deleted main an undo may bring back).
 */
export function references(doc: DocMirror, n: Node): NodeId[] {
  const out: NodeId[] = [];
  const mainRoot = (m: NodeId) => {
    const p = doc.get(m)?.parent;
    return p && doc.get(p)?.kind === "componentSet" ? p : m;
  };
  if (n.instance) out.push(mainRoot(n.instance.componentId));
  const variable = (v: NodeId) => {
    out.push(v);
    const c = doc.get(v)?.parent;
    if (c && doc.get(c)?.kind === "variableCollection") out.push(c);
  };
  for (const v of Object.values(n.boundVariables ?? {})) variable(v);
  for (const value of Object.values(n.variable?.valuesByMode ?? {})) {
    if (value && typeof value === "object" && "type" in value && value.type === "variableAlias") variable(value.id);
  }
  for (const s of Object.values(n.styles ?? {})) if (s) out.push(s);
  for (const c of Object.keys(n.explicitVariableModes ?? {})) out.push(c);
  // Components named by instance-swap values, defaults and preferred values.
  const swaps: unknown[] = Object.values(n.instance?.componentProperties ?? {});
  for (const d of Object.values(n.component?.componentPropertyDefinitions ?? {})) {
    if (d.type === "instanceSwap" && d.defaultValue !== undefined) swaps.push(d.defaultValue);
    for (const p of d.preferredValues ?? []) swaps.push(p.key);
  }
  for (const v of swaps) if (typeof v === "string" && doc.get(v)?.kind === "component") out.push(mainRoot(v));
  return out;
}

const needs = (doc: DocMirror, n: Node) => references(doc, n).filter((d) => !!doc.get(d));

const RANK: Partial<Record<Node["kind"], number>> = { variableCollection: 0, variable: 1, style: 2 };

/** The definitions the layers `ids` (and everything under them) use, and what those use in turn. */
export function definitionsClosure(doc: DocMirror, ids: readonly NodeId[]): Node[] {
  const copied = new Set(ids.flatMap((id) => doc.subtree(id)));
  const roots = new Set<NodeId>();
  const order: NodeId[] = [];
  const queue = [...copied];
  while (queue.length) {
    const n = doc.get(queue.pop()!);
    if (!n) continue;
    for (const root of needs(doc, n)) {
      if (copied.has(root) || roots.has(root)) continue;
      roots.add(root);
      order.push(root);
      // What a definition holds uses things too (a main's layers, a style's variables).
      queue.push(...doc.subtree(root));
    }
  }
  const rank = (id: NodeId) => RANK[doc.get(id)!.kind] ?? 3;
  // A stable sort by kind, like Rust's sort_by_key.
  const sorted = order.map((id, i) => [id, i] as const).sort((a, b) => rank(a[0]) - rank(b[0]) || a[1] - b[1]).map(([id]) => id);
  const out: Node[] = [];
  for (const root of sorted) {
    const kind = doc.get(root)!.kind;
    // A collection goes alone (its variables only as needed); a main or set whole.
    const nodes = kind === "variableCollection" || kind === "variable" || kind === "style" ? [root] : doc.subtree(root);
    for (const id of nodes) {
      const n = doc.get(id);
      if (n) out.push(n);
    }
  }
  return out;
}
