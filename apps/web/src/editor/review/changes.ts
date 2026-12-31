import { pickOps, type BaseValues, type Color, type Node, type NodeId, type Op, type Paint, type Pick } from "@vangogh/engine";
import type { ReviewConflicts } from "../../api";
import { colorToHex } from "../paint/color";
import type { SceneDoc } from "../doc/geometry";

/*
 * A suggestion as a list people can review (docs/16 § Review & suggestions, TODO P2.3.2/P2.3.3):
 * one item per layer — added, removed, moved or changed — with its changed properties shown as
 * before → after, and a conflict flag when the property changed after the AI suggested
 * it. Pure; built from the run's staged ops, the live document and the draft's base values.
 */

export interface PropChange {
  /** The paths this row covers (what Accept/Reject for it picks). */
  paths: string[];
  label: string;
  before: string | null;
  after: string | null;
  /** Swatch colors for before/after when it's a color. */
  beforeColor?: string | null;
  afterColor?: string | null;
  /** The live value changed since the suggestion was made. */
  conflict: boolean;
  /** Values reviewed together as one instance edit, move or stack correction. */
  linked?: string[];
}

export interface LayerChange {
  id: NodeId;
  name: string;
  kind: "added" | "removed" | "changed" | "replaced";
  /** Picking a new descendant also replaces this live root. */
  replaces?: string;
  /** Moved to another parent / position. */
  moved: boolean;
  /** Child order changes decided with this frame's layout. */
  ordered?: number;
  /** Mask or variant assignments included in the new wrapper. */
  linked?: string[];
  /** A new component outside this layer's creation group. */
  requiredComponent?: { id: NodeId; name: string; path?: string };
  /** A deletion can hide earlier set operations on this layer. */
  blockedDeletion?: boolean;
  /** A structural conflict blocks every operation in the row, even a move. */
  blocked?: string;
  props: PropChange[];
}

/** Paths grouped into one row, with a label (first match wins). */
const GROUPS: { match: (path: string) => boolean; key: string; label: string }[] = [
  { match: (p) => p === "fills" || p.startsWith("fills."), key: "fills", label: "Fill" },
  { match: (p) => p === "strokes" || p.startsWith("strokes."), key: "strokes", label: "Stroke" },
  { match: (p) => p === "strokeWeight", key: "strokeWeight", label: "Stroke weight" },
  { match: (p) => p === "autoLayout", key: "autoLayout", label: "Auto layout" },
  { match: (p) => p === "size" || p.startsWith("size."), key: "size", label: "Size" },
  { match: (p) => p === "transform" || p.startsWith("transform."), key: "transform", label: "Position" },
  { match: (p) => p === "cornerRadius", key: "cornerRadius", label: "Corner radius" },
  { match: (p) => p === "cornerSmoothing", key: "cornerSmoothing", label: "Corner smoothing" },
  { match: (p) => p === "arc" || p.startsWith("arc."), key: "arc", label: "Arc" },
  { match: (p) => p === "opacity", key: "opacity", label: "Opacity" },
  { match: (p) => p === "name", key: "name", label: "Name" },
  { match: (p) => p === "visible", key: "visible", label: "Visibility" },
  { match: (p) => p === "locked", key: "locked", label: "Lock" },
  { match: (p) => p === "text.characters", key: "text.characters", label: "Text" },
  { match: (p) => p === "text" || p.startsWith("text."), key: "text", label: "Text style" },
  { match: (p) => p === "line" || p.startsWith("line."), key: "line", label: "Line ends" },
  { match: (p) => p === "screen" || p.startsWith("screen."), key: "screen", label: "Device" },
  { match: (p) => p === "exports", key: "exports", label: "Export settings" },
  { match: (p) => p === "clipsContent", key: "clipsContent", label: "Clip content" },
  { match: (p) => p === "boundVariables" || p.startsWith("boundVariables."), key: "boundVariables", label: "Variables" },
  { match: (p) => p === "styles" || p.startsWith("styles."), key: "styles", label: "Styles" },
  { match: (p) => p === "explicitVariableModes" || p.startsWith("explicitVariableModes."), key: "explicitVariableModes", label: "Variable modes" },
];

const groupOf = (path: string) => GROUPS.find((g) => g.match(path)) ?? { key: path, label: path };

/** Read a dotted path from a node (`size.w`, `text.fontSize`). */
function readPath(n: Node | undefined, path: string): unknown {
  let cur: unknown = n;
  for (const part of path.split(".")) {
    if (cur === null || typeof cur !== "object") return undefined;
    cur = (cur as Record<string, unknown>)[part];
  }
  return cur;
}

/** Write a dotted path into a plain copy (for previewing a node after its set ops). */
function writePath(obj: Record<string, unknown>, path: string, value: unknown) {
  const parts = path.split(".");
  let cur = obj;
  for (const part of parts.slice(0, -1)) {
    const next = cur[part];
    cur[part] = next && typeof next === "object" ? { ...(next as Record<string, unknown>) } : {};
    cur = cur[part] as Record<string, unknown>;
  }
  cur[parts.at(-1)!] = value;
}

// A typed node serializes f32 as a short decimal. A draft base or Set op uses
// serde_json::Value, which widens the same f32 to f64 first. Compare only schema
// f32 fields at their stored precision. Geometry (including gradient handles) is f64.
function isFloat32(path: string): boolean {
  return path === "opacity" ||
    /(?:^|\.)(?:color|background|valuesByMode\.[^.]+)\.[rgba]$/.test(path) ||
    /(?:^|\.)(?:fills|strokes|paints)\.\d+\.(?:opacity|scale|stops\.\d+\.position|filters\.[^.]+)$/.test(path);
}

// Base JSON object keys can arrive in a different order than the live node.
function deepEqual(a: unknown, b: unknown, path: string): boolean {
  if (a === b) return true;
  if (typeof a === "number" && typeof b === "number") return isFloat32(path) && Math.fround(a) === Math.fround(b);
  if (!a || !b || typeof a !== "object" || typeof b !== "object" || Array.isArray(a) !== Array.isArray(b)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((k) =>
    Object.hasOwn(b, k) && deepEqual((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k], `${path}.${k}`));
}

function changed(live: Node | undefined, path: string, base?: Record<string, unknown>): boolean {
  return !!base && Object.hasOwn(base, path) && (!live || !deepEqual(readPath(live, path) ?? null, base[path], path));
}
const num = (v: number) => String(Math.round(v * 100) / 100);

const firstColor = (paints: unknown): { css: string; text: string } | null => {
  const p = Array.isArray(paints) ? (paints as Paint[]).filter((x) => x.visible !== false).at(-1) : undefined;
  if (!p || p.type !== "solid") return null;
  const hex = colorToHex(p.color as Color);
  const alpha = Math.round((p.opacity ?? 1) * (p.color.a ?? 1) * 100);
  return { css: hex, text: alpha < 100 ? `${hex} · ${alpha}%` : hex };
};

/** The names of the definitions (variables, styles) a map of links points at: "color/bg, radius/card"; "None" when empty. */
function linkNames(links: unknown, nameOf: (id: NodeId) => string | undefined): string {
  const ids = links && typeof links === "object" ? [...new Set(Object.values(links as Record<string, unknown>).filter((v): v is string => typeof v === "string"))] : [];
  return ids.length ? ids.map((id) => nameOf(id) ?? "a deleted one").join(", ") : "None";
}

/** One property group of a node, formatted for people. */
function show(n: Node | undefined, key: string, nameOf: (id: NodeId) => string | undefined = () => undefined): { text: string | null; color?: string | null } {
  if (!n) return { text: null };
  switch (key) {
    case "boundVariables":
    case "styles":
      return { text: linkNames(n[key], nameOf) };
    case "fills":
    case "strokes": {
      const c = firstColor(n[key]);
      return c ? { text: c.text, color: c.css } : { text: "None", color: null };
    }
    case "autoLayout": {
      const layout = n.autoLayout;
      if (!layout) return { text: "Off" };
      const mode = { horizontal: "Horizontal", vertical: "Vertical", grid: "Grid" }[layout.mode];
      return { text: layout.mode === "grid" || layout.mainAlign === "spaceBetween" ? mode : `${mode} · ${num(layout.gap)} gap` };
    }
    case "size":
      return { text: n.kind === "line" ? `${num(n.size.w)} long` : `${num(n.size.w)} × ${num(n.size.h)}` };
    case "transform":
      return { text: `${num(n.transform.e)}, ${num(n.transform.f)}` };
    case "opacity":
      return { text: `${Math.round(n.opacity * 100)}%` };
    case "visible":
      return { text: n.visible ? "Visible" : "Hidden" };
    case "locked":
      return { text: n.locked ? "Locked" : "Unlocked" };
    case "text.characters": {
      const t = n.text?.characters ?? "";
      return { text: t.length > 40 ? `“${t.slice(0, 40)}…”` : `“${t}”` };
    }
    case "text":
      return { text: n.text ? `${n.text.fontSize}px · ${n.text.fontWeight}` : null };
    case "cornerRadius":
    case "strokeWeight":
      return { text: num(n[key]) };
    case "name":
      return { text: n.name };
    case "screen":
      return { text: n.screen?.device ?? "None" };
    default: {
      const v = readPath(n, key);
      return { text: v === undefined ? null : typeof v === "object" ? "…" : String(v) };
    }
  }
}

/** Local decisions keep operation identities. An earlier decision's acknowledgement
 * can replace the draft during Undo, so match fresh wire copies within their layer. */
export function orderOwnerFor(original: readonly Op[], check?: ReviewConflicts) {
  if (!check?.orderLinks?.length) return;
  const input = (i: number) => original[check.inputIndices?.[i] ?? i];
  const known = new WeakSet(original);
  const links = new Map<NodeId, [Op, Op][]>();
  const owners = new Map(check.orderLinks);
  for (const [child, owner] of check.orderLinks) {
    const edit = input(child);
    // A move belongs to its local position. That position may in turn
    // belong to a checked correction involving other layers.
    const decision = input(owners.get(owner) ?? owner);
    if (!edit || edit.op === "create" || !decision) continue;
    if (!links.has(edit.id)) links.set(edit.id, []);
    links.get(edit.id)!.push([edit, decision]);
  }
  return (op: Op) => {
    if (op.op === "create") return;
    return links.get(op.id)?.find(([edit]) => known.has(op) ? edit === op : deepEqual(edit, op, ""))?.[1];
  };
}

/** Serialize the exact fields disclosed on a linked property row. This also
 * keeps a whole-layer decision on an independent child from taking its hidden
 * fields. Old and new journals replay the same explicit picks. */
export function linkedPicks(original: readonly Op[], picks: Pick[], check: ReviewConflicts, owner: ReturnType<typeof orderOwnerFor>): Pick[] {
  if (!owner) return picks;
  const input = (i: number) => original[check.inputIndices?.[i] ?? i];
  const children = new Set<NodeId>();
  for (const [child, parent] of check.orderLinks ?? []) {
    const edit = input(child);
    const decision = input(parent);
    if (edit?.op === "set" && decision?.op === "set" &&
      (decision.path === "instance" || (decision.path === "transform" && edit.path === "transform"))) children.add(edit.id);
  }
  if (!children.size) return picks;
  const direct = check.inputIndices?.map(inputIndex => original[inputIndex]!) ?? original;
  const selected = new Map(picks.map(p => [p.id, p]));
  const fields = new Map<NodeId, Set<string>>();
  for (const op of pickOps(direct, picks, owner)[0]) {
    // Wrappers and moves include their local coordinates and layout flags
    // automatically. Sending those paths again could pick independent edits.
    if (op.op !== "set" || !children.has(op.id)) continue;
    const decision = owner(op);
    if (decision?.op === "create" || (decision?.op === "set" && decision.path === "transform" && op.path === "layout")) continue;
    if (!fields.has(op.id)) fields.set(op.id, new Set());
    fields.get(op.id)!.add(op.path);
  }
  for (const [id, paths] of fields) selected.set(id, { id, paths: [...paths] });
  return [...selected.values()];
}

/**
 * The changes a run stages, per layer, in the order they were first touched. `doc` is the live
 * document; `base` the values the draft replaced (conflict when the live value differs).
 */
export function describeChanges(doc: SceneDoc, ops: readonly Op[], base: BaseValues | undefined, check?: ReviewConflicts, original = ops): LayerChange[] {
  const order = new Set<NodeId>();
  const created = new Map<NodeId, Node>();
  const deleted = new Set<NodeId>();
  const originalDeletes = new Set<NodeId>();
  const moved = new Set<NodeId>();
  const orderOwner = orderOwnerFor(original, check);
  const ordered = new Map<NodeId, number>();
  const linked = new Map<string, Map<string, string>>();
  const sets = new Map<NodeId, Map<string, unknown>>();
  // Local decisions remove items without cloning them. The server's indices
  // refer to the complete preview, including auto-layout and instance updates.
  const direct = check?.inputIndices && new Set(check.inputIndices.map((i) => original[i]));
  for (const op of ops) {
    if (op.op === "create") created.set(op.node.id, op.node);
    if (direct && !direct.has(op)) continue;
    const owner = orderOwner?.(op);
    if (owner) {
      if (op.op === "move" && owner.op === "set" && (owner.path === "transform" || owner.path === "layout")) {
        const row = `${owner.id}/${owner.path}`;
        if (!linked.has(row)) linked.set(row, new Map());
        const target = doc.get(op.parent)?.name ?? op.parent;
        const flag = owner.path === "layout" ? " · Ignore auto layout" : "";
        linked.get(row)!.set(`${op.id}/parent`, `${doc.get(op.id)?.name ?? op.id} · Move to ${target}${flag}`);
      } else if (op.op === "move") {
        const id = owner.op === "create" ? owner.node.id : owner.id;
        ordered.set(id, (ordered.get(id) ?? 0) + 1);
      } else if (op.op === "set" && owner.op === "create" && op.path !== "transform" && op.path !== "layout") {
        const id = owner.node.id;
        const layer = doc.get(op.id)?.name ?? op.id;
        const role = op.path === "name" ? `Variant ${op.value}`
          : op.path === "mask" ? (op.value ? `Mask · ${op.value}` : "Remove mask")
          : "Move property definitions to the set";
        if (!linked.has(id)) linked.set(id, new Map());
        linked.get(id)!.set(`${op.id}/${op.path}`, `${layer} · ${role}`);
      } else if (op.op === "set" && owner.op === "set" && (owner.path === "instance" || owner.path === "transform")) {
        const live = doc.get(op.id);
        const copy = { ...live };
        writePath(copy, op.path, op.value);
        const path = op.path === "text" && live?.text?.characters !== copy.text?.characters ? "text.characters" : op.path;
        const { key, label } = groupOf(path);
        const before = show(live, key).text;
        const after = live && show(copy as Node, key).text;
        const row = `${owner.id}/${owner.path}`;
        if (!linked.has(row)) linked.set(row, new Map());
        const change = owner.path === "transform" && op.path === "layout" ? "Ignore auto layout" : `${label} ${before ?? "—"} → ${after ?? "—"}`;
        linked.get(row)!.set(`${op.id}/${op.path}`, `${live?.name ?? op.id} · ${change}`);
      }
      continue;
    }
    switch (op.op) {
      case "create":
        // Restoring a component or replacing a shape can reclaim its ID.
        // Earlier edits belong to the version that was deleted.
        deleted.delete(op.node.id);
        sets.delete(op.node.id);
        moved.delete(op.node.id);
        order.add(op.node.id);
        break;
      case "delete":
        order.add(op.id);
        if (!created.has(op.id)) originalDeletes.add(op.id);
        deleted.add(op.id);
        break;
      case "move":
        order.add(op.id);
        moved.add(op.id);
        break;
      case "set": {
        order.add(op.id);
        if (!sets.has(op.id)) sets.set(op.id, new Map());
        // If a parent path was rewritten after a child, the last write wins.
        const writes = sets.get(op.id)!;
        writes.delete(op.path);
        writes.set(op.path, op.value);
        break;
      }
    }
  }
  // A new subtree must be accepted or rejected together. Apply the same
  // selection rule to blocked descendants as the client and server decisions.
  const blockedTree = new Set<NodeId>();
  if (check && created.size) {
    const blocked = Object.keys(check.blocked).filter((id) => created.has(id)).map((id) => ({ id }));
    if (blocked.length) {
      for (const op of pickOps(ops, blocked)[0]) if (op.op === "create") blockedTree.add(op.node.id);
    }
  }
  // Picking any layer in a created tree takes the whole tree, including
  // a deletion that made room for the new root and any instance links.
  const root = new Map<NodeId, NodeId>();
  if (originalDeletes.size || check?.requiredComponents?.length) {
    for (const node of created.values()) root.set(node.id, (node.parent && root.get(node.parent)) || node.id);
  }
  const out: LayerChange[] = [];
  for (const id of order) {
    const live = doc.get(id);
    const blocked = check?.blocked[id] ?? (blockedTree.has(id) ? "Another layer in the proposed group has a conflict." : undefined);
    const stale = (path: string) => check?.stale[id]?.includes(path) || changed(live, path, base?.[id]);
    if (created.has(id) && !deleted.has(id)) {
      const name = sets.get(id)?.get("name");
      const group = root.get(id);
      const replaces = group && originalDeletes.has(group) ? doc.get(group)?.name : undefined;
      out.push({
        id, name: typeof name === "string" ? name : created.get(id)!.name,
        kind: live && replaces !== undefined ? "replaced" : "added", replaces,
        moved: false, ordered: ordered.get(id), linked: linked.has(id) ? [...linked.get(id)!.values()] : undefined, props: [], blocked,
      });
      continue;
    }
    if (deleted.has(id)) {
      if (!live && created.has(id)) continue;
      const blockedDeletion = [...(sets.get(id)?.keys() ?? [])].some(stale);
      out.push({ id, name: live?.name ?? id, kind: "removed", moved: false, props: [], blockedDeletion, blocked });
      continue;
    }
    // Changed: group its set ops into rows.
    const groups = new Map<string, { label: string; paths: string[] }>();
    for (const path of sets.get(id)?.keys() ?? []) {
      const g = groupOf(path);
      if (!groups.has(g.key)) groups.set(g.key, { label: g.label, paths: [] });
      groups.get(g.key)!.paths.push(path);
    }
    let after: Node | undefined;
    if (live) {
      const copy = { ...live }; // writePath copies only the ancestors of each edited path
      for (const [path, v] of sets.get(id) ?? []) writePath(copy, path, v);
      after = copy as unknown as Node;
    }
    const props: PropChange[] = [...groups.entries()].map(([key, g]) => {
      const nameOf = (ref: NodeId) => doc.get(ref)?.name;
      const b = show(live, key, nameOf);
      const a = show(after, key, nameOf);
      const conflict = g.paths.some(stale);
      const edits = linked.get(`${id}/${key}`);
      if (edits) {
        const details = [...edits.values()];
        if (key === "transform") details.unshift(`${live?.name ?? id} · Position ${b.text ?? "—"} → ${a.text ?? "—"}`);
        const label = key === "instance" ? "Instance changes" : [...edits.keys()].some(k => k.endsWith("/transform")) ? "Stack spacing" : "Move";
        return { paths: g.paths, label, before: null, after: null, linked: details, conflict };
      }
      return { paths: g.paths, label: g.label, before: b.text, after: a.text, beforeColor: b.color, afterColor: a.color, conflict };
    });
    out.push({ id, name: (after ?? live)?.name ?? id, kind: "changed", moved: moved.has(id), ordered: ordered.get(id), props, blocked });
  }
  if (check?.requiredComponents?.length) {
    const needs = new Map<NodeId, LayerChange["requiredComponent"]>();
    for (const [i, main] of check.requiredComponents) {
      const op = original[check.inputIndices?.[i] ?? i];
      const component = created.get(main);
      if (!op || !component) continue;
      const id = op.op === "create" ? op.node.id : op.id;
      const group = root.get(id);
      if (group !== root.get(main)) {
        needs.set(group ?? id, { id: main, name: component.name, path: !group && op.op === "set" ? op.path : undefined });
      }
    }
    for (const change of out) change.requiredComponent = needs.get(root.get(change.id) ?? change.id);
  }
  return out;
}

/** What Accept/Reject on a whole layer row picks. */
export const pickLayer = (c: LayerChange): Pick => ({ id: c.id });

/** What Accept/Reject on one property row picks. */
export const pickProp = (c: LayerChange, p: PropChange): Pick => ({ id: c.id, paths: p.paths });

/** "3 layers · 5 changes" */
export function changeCount(list: readonly LayerChange[]): number {
  return list.reduce((n, c) => n + Math.max(1, c.props.length + (c.moved ? 1 : 0)), 0);
}

/**
 * Keep conflicting rows staged until explicitly rejected. A property pick also includes
 * descendants on the server, so never send a parent path that would include a conflict.
 * Return the original picks if nothing changed, and [] if nothing can be accepted.
 */
export function safeAcceptance(changes: LayerChange[], picks: Pick[] | null): Pick[] | null {
  if (!picks && !changes.some(c => c.blocked || c.blockedDeletion || c.props.some(p => p.conflict))) return null;
  const selected = picks && new Map(picks.map((p) => [p.id, p]));
  let skipped = false;
  const safe: Pick[] = [];
  for (const c of changes) {
    const pick = selected?.get(c.id);
    if (selected && !pick) continue;
    if (c.blocked || c.blockedDeletion) {
      skipped = true;
      continue;
    }
    const blocked = c.props.filter((p) => p.conflict).flatMap((p) => p.paths);
    const paths = pick?.paths ?? c.props.flatMap((p) => p.paths);
    const allowed = paths.filter((path) => !blocked.some((b) => b === path || b.startsWith(path + ".")));
    if (allowed.length === paths.length) safe.push(pick ?? pickLayer(c));
    else {
      skipped = true;
      if (allowed.length) safe.push({ id: c.id, paths: allowed });
    }
  }
  return skipped ? safe : picks;
}

/** How many of `changeCount`'s changes acceptance can take now: conflicting properties and
 * blocked layers stay staged (see `safeAcceptance`). "Accept other 2" names this number. */
export function safeCount(list: readonly LayerChange[]): number {
  return list.reduce((n, c) => {
    if (c.blocked || c.blockedDeletion) return n;
    const conflicting = c.props.filter((p) => p.conflict).length;
    return n + Math.max(0, Math.max(1, c.props.length + (c.moved ? 1 : 0)) - conflicting);
  }, 0);
}
