import type { DocMirror, Node, NodeId } from "@vangogh/engine";
import { IconButton, Menu, MenuContent, MenuLabel, MenuRadioGroup, MenuRadioItem, MenuSub, MenuSubContent, MenuSubTrigger, MenuTrigger, Select } from "@vangogh/ui";
import { IconMode, IconVariable } from "@vangogh/ui/icons";
import { run } from "../doc/actions";
import { useDoc } from "../doc/useFileSync";
import { collectionOf, collections, isAlias } from "./variables";

/*
 * Variable modes on layers and pages (Figma § 9): the Appearance header's "Apply variable mode"
 * icon — offered when the layer or its contents use a collection with more than one mode (on a
 * page: when any collection has) — lists those collections, each with Auto (the inherited choice,
 * the default named) and its modes. Choosing one is `node.setMode`, one undo step; Auto removes it.
 */

const AUTO = "__auto__";

const multiMode = (doc: DocMirror) => collections(doc).filter((c) => c.variableCollection!.modes.length > 1);

/**
 * Walk the layers and everything inside them, reporting each collection their variables come
 * from (their styles' variables too, aliases followed) until `found` returns true.
 */
function walkCollections(doc: DocMirror, ids: readonly NodeId[], found: (collection: NodeId) => boolean): void {
  const seen = new Set<NodeId>();
  // True once `found` says stop.
  const visit = (variable: NodeId): boolean => {
    if (seen.has(variable)) return false;
    seen.add(variable);
    const col = collectionOf(doc, variable);
    if (col && found(col.id)) return true;
    for (const v of Object.values(doc.get(variable)?.variable?.valuesByMode ?? {})) if (isAlias(v) && visit(v.id)) return true;
    return false;
  };
  const stack = [...ids];
  while (stack.length) {
    const id = stack.pop()!;
    const node = doc.get(id);
    if (!node) continue;
    for (const v of Object.values(node.boundVariables ?? {})) if (visit(v)) return;
    // Styles applied to the layer bind variables too.
    for (const s of Object.values(node.styles ?? {})) for (const v of Object.values(s ? (doc.get(s)?.boundVariables ?? {}) : {})) if (visit(v)) return;
    stack.push(...doc.children(id));
  }
}

/** Multi-mode collections whose variables the layers (and everything inside them) use, aliases followed. */
export function relevantCollections(doc: DocMirror, ids: readonly NodeId[], page: boolean): Node[] {
  const multi = multiMode(doc);
  if (page || !multi.length) return multi;
  const used = new Set<NodeId>();
  walkCollections(doc, ids, (c) => (used.add(c), false));
  return multi.filter((c) => used.has(c.id));
}

/**
 * Whether the mode icon shows: some multi-mode collection is relevant. It runs on every document
 * change while the Design tab shows, so it stops at the first variable that makes it true.
 */
export function offersModes(doc: DocMirror, ids: readonly NodeId[], page: boolean): boolean {
  const multi = new Set(multiMode(doc).map((c) => c.id));
  if (page || !multi.size) return multi.size > 0;
  let hit = false;
  walkCollections(doc, ids, (c) => (hit = multi.has(c)));
  return hit;
}

/** The explicit mode the layers share for `collection`: a mode id, null (Auto) or "mixed". */
function chosen(nodes: readonly Node[], collection: NodeId): NodeId | null | "mixed" {
  const each = nodes.map((n) => n.explicitVariableModes?.[collection] ?? null);
  return each.every((m) => m === each[0]) ? (each[0] ?? null) : "mixed";
}

function setMode(ids: readonly NodeId[], collection: NodeId, mode: NodeId | null) {
  return run({ command: "node.setMode", args: { ids: [...ids], collection, mode } });
}

function ModeChoices({ nodes, collection }: { nodes: readonly Node[]; collection: Node }) {
  const data = collection.variableCollection!;
  const current = chosen(nodes, collection.id);
  const def = data.modes.find((m) => m.modeId === data.defaultModeId)?.name ?? data.modes[0]?.name;
  return (
    <MenuRadioGroup
      value={current === "mixed" ? "" : (current ?? AUTO)}
      onValueChange={(v) =>
        void setMode(
          nodes.map((n) => n.id),
          collection.id,
          v === AUTO ? null : v,
        )
      }
    >
      <MenuRadioItem value={AUTO}>Auto ({def})</MenuRadioItem>
      {data.modes.map((m) => (
        <MenuRadioItem key={m.modeId} value={m.modeId}>
          {m.name}
        </MenuRadioItem>
      ))}
    </MenuRadioGroup>
  );
}

/** The header icon and its menu; nothing when no collection with modes is relevant. */
export function ModeMenu({ nodes, page = false }: { nodes: readonly Node[]; page?: boolean }) {
  const offered = useDoc((s) => !!s.doc && offersModes(s.doc, nodes.map((n) => n.id), page));
  if (!offered) return null;
  return (
    <Menu>
      <MenuTrigger asChild>
        <IconButton label="Apply variable mode" icon={<IconMode />} size="sm" />
      </MenuTrigger>
      <MenuContent align="end">
        <MenuLabel>Variable modes</MenuLabel>
        <ModeMenuCollections nodes={nodes} page={page} />
      </MenuContent>
    </Menu>
  );
}

/** The menu's collections, read only while it is open. */
function ModeMenuCollections({ nodes, page }: { nodes: readonly Node[]; page: boolean }) {
  const cols = useDoc((s) => (s.doc ? relevantCollections(s.doc, nodes.map((n) => n.id), page) : []), (a, b) => a.length === b.length && a.every((c, i) => c === b[i]));
  return cols.map((c) => {
    const cur = chosen(nodes, c.id);
    const name = cur === "mixed" ? "Mixed" : cur ? (c.variableCollection!.modes.find((m) => m.modeId === cur)?.name ?? "Auto") : "Auto";
    return (
      <MenuSub key={c.id}>
        <MenuSubTrigger icon={<IconVariable />} hint={name}>{c.name}</MenuSubTrigger>
        <MenuSubContent>
          <ModeChoices nodes={nodes} collection={c} />
        </MenuSubContent>
      </MenuSub>
    );
  });
}

/** One row per collection the layers set a mode for explicitly (under Appearance / Page): change it, or back to Auto. */
export function ModeRows({ nodes }: { nodes: readonly Node[] }) {
  const cols = useDoc((s) => (s.doc ? collections(s.doc) : []), (a, b) => a.length === b.length && a.every((c, i) => c === b[i]));
  const set = cols.filter((c) => nodes.some((n) => n.explicitVariableModes?.[c.id]));
  if (!set.length) return null;
  return (
    <div className="mode-rows">
      {set.map((c) => {
        const cur = chosen(nodes, c.id);
        const data = c.variableCollection!;
        const def = data.modes.find((m) => m.modeId === data.defaultModeId)?.name ?? "";
        return (
          <div key={c.id} className="prop-row mode-row">
            <IconMode className="mode-row__icon" aria-hidden />
            <span className="prop-label u-truncate" title={c.name}>
              {c.name}
            </span>
            <Select<string>
              ariaLabel={`${c.name} mode`}
              value={cur === "mixed" ? "mixed" : (cur ?? AUTO)}
              onChange={(v) =>
                void setMode(
                  nodes.map((n) => n.id),
                  c.id,
                  v === AUTO ? null : v,
                )
              }
              options={[
                ...(cur === "mixed" ? [{ value: "mixed", label: "Mixed", disabled: true }] : []),
                { value: AUTO, label: `Auto (${def})` },
                ...data.modes.map((m) => ({ value: m.modeId, label: m.name })),
              ]}
            />
          </div>
        );
      })}
    </div>
  );
}
