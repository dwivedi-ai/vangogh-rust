import type { Color, DocMirror, Node, NodeId, NodeKind, VariableMode, VariableScope, VariableType, VariableValue } from "@vangogh/engine";
import { isFrameLike, isSceneKind } from "@vangogh/engine";

/*
 * The variables model the editor reads (docs/08, Figma's Local variables): collections and their
 * variables in the `definitions` subtree, slash groups, value resolution in a layer's modes, and
 * which variables a field offers (type + scope, as Rust's `bindable_field`). Pure functions of the
 * document mirror, unit tested in variables.test.ts.
 */

export const TYPE_LABEL: Record<VariableType, string> = { color: "Color", float: "Number", string: "String", boolean: "Boolean" };
/** Creation order in Figma's "+ Create variable" menu. */
export const TYPES: readonly VariableType[] = ["color", "float", "string", "boolean"];

/** The children of the document's `definitions` node of one kind, in order. */
export function definitionsOf(doc: DocMirror, kind: NodeKind): Node[] {
  const defs = doc.definitions();
  if (!defs) return [];
  return doc.children(defs).map((id) => doc.get(id)).filter((n): n is Node => n?.kind === kind);
}

export function collections(doc: DocMirror): Node[] {
  return definitionsOf(doc, "variableCollection").filter((n) => n.variableCollection);
}

/** A collection's variables, in order. */
export function variablesOf(doc: DocMirror, collection: NodeId): Node[] {
  return doc.children(collection).map((id) => doc.get(id)).filter((n): n is Node => !!n?.variable);
}

/** "color/bg/surface" → ["color", "bg"]. */
export function groupOf(name: string): string[] {
  const parts = name.split("/");
  return parts.slice(0, -1);
}

/** "color/bg/surface" → "surface". */
export function leafOf(name: string): string {
  return name.slice(name.lastIndexOf("/") + 1);
}

/** A slash group as a path string ("color/bg"); "" is the collection itself. */
export function groupKey(name: string): string {
  return groupOf(name).join("/");
}

/** Whether `name` is in `group` or one of its subgroups ("" = everything). */
export function inGroup(name: string, group: string): boolean {
  return group === "" || name.startsWith(`${group}/`);
}

export interface GroupNode {
  /** Full path ("color/bg"). */
  path: string;
  /** Last segment ("bg"). */
  name: string;
  children: GroupNode[];
  /** Variables directly and in subgroups. */
  count: number;
}

/** The slash groups of `names` as a tree (first-appearance order, as Figma's sidebar). */
export function groupTree(names: readonly string[]): GroupNode[] {
  const root: GroupNode = { path: "", name: "", children: [], count: 0 };
  for (const name of names) {
    let at = root;
    at.count++;
    for (const seg of groupOf(name)) {
      const path = at.path ? `${at.path}/${seg}` : seg;
      let next = at.children.find((c) => c.path === path);
      if (!next) {
        next = { path, name: seg, children: [], count: 0 };
        at.children.push(next);
      }
      next.count++;
      at = next;
    }
  }
  return root.children;
}

/** Rows of the variables table: a header per group that has variables directly in it, then them. */
type TableRow = { kind: "group"; path: string } | { kind: "variable"; id: NodeId };

export function tableRows(vars: readonly Node[]): TableRow[] {
  const rows: TableRow[] = [];
  // Variables group by their full group path, in first-appearance order (Figma's table).
  const order: string[] = [];
  const byGroup = new Map<string, NodeId[]>();
  for (const v of vars) {
    const g = groupKey(v.name);
    if (!byGroup.has(g)) {
      byGroup.set(g, []);
      order.push(g);
    }
    byGroup.get(g)!.push(v.id);
  }
  for (const g of order) {
    if (g) rows.push({ kind: "group", path: g });
    for (const id of byGroup.get(g)!) rows.push({ kind: "variable", id });
  }
  return rows;
}

export function isAlias(v: VariableValue | undefined): v is { type: "variableAlias"; id: NodeId } {
  return typeof v === "object" && v !== null && "type" in v && (v as { type: string }).type === "variableAlias";
}

export function isColor(v: VariableValue | undefined): v is Color {
  return typeof v === "object" && v !== null && "r" in v;
}

/** The collection a variable belongs to. */
export function collectionOf(doc: DocMirror, variable: NodeId): Node | undefined {
  const p = doc.get(variable)?.parent;
  const c = p ? doc.get(p) : undefined;
  return c?.variableCollection ? c : undefined;
}

/** The modes a layer (or page) uses per collection: nearest explicit choice up its ancestors, else the default. */
export function activeModes(doc: DocMirror, node: NodeId | null): Record<NodeId, NodeId> {
  const out: Record<NodeId, NodeId> = {};
  const chain = node ? [node, ...doc.ancestors(node)] : [];
  for (const id of chain) {
    const explicit = doc.get(id)?.explicitVariableModes;
    if (!explicit) continue;
    for (const [col, mode] of Object.entries(explicit)) if (!(col in out)) out[col] = mode;
  }
  for (const c of collections(doc)) if (!(c.id in out)) out[c.id] = c.variableCollection!.defaultModeId;
  return out;
}

/**
 * A variable's literal value in `modes` (collection → mode; others use their defaults), aliases
 * followed in each target's own collection mode. Undefined for a missing variable or a cycle.
 */
export function resolveValue(doc: DocMirror, variable: NodeId, modes: Record<NodeId, NodeId> = {}, mode?: NodeId): VariableValue | undefined {
  let id = variable;
  let first = true;
  for (let hops = 0; hops < 64; hops++) {
    const n = doc.get(id);
    const col = collectionOf(doc, id);
    if (!n?.variable || !col) return undefined;
    const m = first && mode ? mode : (modes[col.id] ?? col.variableCollection!.defaultModeId);
    first = false;
    const v = n.variable.valuesByMode[m];
    if (!isAlias(v)) return v;
    id = v.id;
  }
  return undefined;
}

/**
 * Whether making `variable` alias `target` in `mode` would make a cycle (or alias itself). As in
 * the store (`Doc::alias_cycle`), an alias inside a collection keeps the mode; one into another
 * collection may land in any of its modes.
 */
export function aliasMakesCycle(doc: DocMirror, variable: NodeId, mode: NodeId, target: NodeId): boolean {
  if (target === variable) return true;
  const follow = (from: NodeId, m: NodeId, to: NodeId): [NodeId, NodeId][] => {
    const col = collectionOf(doc, to);
    if (!col) return [];
    return col.id === collectionOf(doc, from)?.id ? [[to, m]] : col.variableCollection!.modes.map((x) => [to, x.modeId]);
  };
  const seen = new Set<string>();
  const stack = follow(variable, mode, target);
  while (stack.length) {
    const [id, m] = stack.pop()!;
    if (id === variable && m === mode) return true;
    if (seen.has(`${id} ${m}`)) continue;
    seen.add(`${id} ${m}`);
    const v = doc.get(id)?.variable?.valuesByMode[m];
    if (isAlias(v)) stack.push(...follow(id, m, v.id));
  }
  return false;
}

/* ---------- Bindable fields (Rust `vangogh_schema::bindable_field`) ---------- */

export interface BindableField {
  type: VariableType;
  /** null: no scope narrows it (booleans, layout grids). */
  scope: VariableScope | null;
}

const num = (s: string | undefined) => s !== undefined && /^\d+$/.test(s);

/** The field at `path` of a node of `kind`, when a variable can be bound to it there. */
export function bindableField(kind: NodeKind, path: string): BindableField | null {
  const segs = path.split(".");
  const f = (type: VariableType, scope: VariableScope | null): BindableField => ({ type, scope });
  const fillScope: VariableScope = kind === "text" ? "textFill" : isFrameLike(kind) || kind === "section" ? "frameFill" : "shapeFill";
  const paint = (rest: string[], scope: VariableScope | null) =>
    (rest.length === 2 && num(rest[0]) && rest[1] === "color") || (rest.length === 4 && num(rest[0]) && rest[1] === "stops" && num(rest[2]) && rest[3] === "color") ? f("color", scope) : null;
  const effect = (rest: string[]) =>
    rest.length === 2 && num(rest[0]) ? (rest[1] === "color" ? f("color", "effectColor") : ["x", "y", "blur", "spread"].includes(rest[1]!) ? f("float", "effectFloat") : null) : null;
  const grid = (rest: string[]) =>
    rest.length === 2 && num(rest[0]) ? (rest[1] === "color" ? f("color", null) : ["count", "size", "gutter", "margin"].includes(rest[1]!) ? f("float", null) : null) : null;
  const text = (rest: string[], content: boolean): BindableField | null => {
    if (rest.length !== 1) return null;
    const scopes: Record<string, BindableField> = {
      fontFamily: f("string", "fontFamily"),
      fontWeight: f("float", "fontWeight"),
      fontSize: f("float", "fontSize"),
      lineHeight: f("float", "lineHeight"),
      letterSpacing: f("float", "letterSpacing"),
      paragraphSpacing: f("float", "paragraphSpacing"),
      paragraphIndent: f("float", "paragraphIndent"),
    };
    if (rest[0] === "characters") return content ? f("string", "textContent") : null;
    return scopes[rest[0]!] ?? null;
  };
  if (kind === "style") {
    const [a, b, ...rest] = segs;
    if (a !== "style") return null;
    if (b === "paints") return paint(rest, null);
    if (b === "text") return text(rest, false);
    if (b === "effects") return effect(rest);
    if (b === "layoutGrids") return grid(rest);
    return null;
  }
  if (!isSceneKind(kind)) return null;
  const frame = isFrameLike(kind);
  const [head, ...rest] = segs;
  switch (head) {
    case "fills":
      return paint(rest, fillScope);
    case "strokes":
      return paint(rest, "strokeColor");
    case "strokeWeight":
      return rest.length ? null : f("float", "strokeFloat");
    case "strokeStyle":
      return rest[0] === "weights" && ["top", "right", "bottom", "left"].includes(rest[1]!) && rest.length === 2 ? f("float", "strokeFloat") : null;
    case "cornerRadius":
      return !rest.length && (frame || kind === "rectangle") ? f("float", "cornerRadius") : null;
    case "opacity":
      return rest.length ? null : f("float", "opacity");
    case "visible":
      return rest.length ? null : f("boolean", null);
    case "size":
      return rest.length === 1 && (rest[0] === "w" || rest[0] === "h") ? f("float", "widthHeight") : null;
    case "layout":
      return rest.length === 1 && ["minW", "maxW", "minH", "maxH"].includes(rest[0]!) ? f("float", "widthHeight") : null;
    case "autoLayout":
      if (!frame) return null;
      if (rest.length === 1 && (rest[0] === "gap" || rest[0] === "crossGap")) return f("float", "gap");
      if (rest.length === 2 && rest[0] === "padding" && ["top", "right", "bottom", "left"].includes(rest[1]!)) return f("float", "gap");
      if (rest.length === 2 && rest[0] === "grid" && (rest[1] === "columnGap" || rest[1] === "rowGap")) return f("float", "gap");
      return null;
    case "effects":
      return effect(rest);
    case "layoutGrids":
      return frame ? grid(rest) : null;
    case "text":
      return kind === "text" ? text(rest, true) : null;
    default:
      return null;
  }
}

/** Whether a variable with `scopes` is offered for `field` (Rust `BindableField::offers`). */
export function offers(field: BindableField, scopes: readonly VariableScope[]): boolean {
  if (field.scope === null) return true;
  return scopes.includes("allScopes") || scopes.includes(field.scope) || (["frameFill", "shapeFill", "textFill"].includes(field.scope) && scopes.includes("allFills"));
}

/* ---------- Scopes, as Figma's Edit variable ▸ Scope tab lists them ---------- */

interface ScopeOption {
  scope: VariableScope;
  label: string;
  /** Indented under the option before it (Fill ▸ Frame / Shape / Text). */
  sub?: boolean;
}

export const SCOPE_OPTIONS: Record<VariableType, readonly ScopeOption[]> = {
  color: [
    { scope: "allFills", label: "Fill" },
    { scope: "frameFill", label: "Frame", sub: true },
    { scope: "shapeFill", label: "Shape", sub: true },
    { scope: "textFill", label: "Text", sub: true },
    { scope: "strokeColor", label: "Stroke" },
    { scope: "effectColor", label: "Effects" },
  ],
  float: [
    { scope: "cornerRadius", label: "Corner radius" },
    { scope: "widthHeight", label: "Width and height" },
    { scope: "gap", label: "Gap" },
    { scope: "strokeFloat", label: "Stroke" },
    { scope: "opacity", label: "Layer opacity" },
    { scope: "colorOpacity", label: "Color opacity" },
    { scope: "effectFloat", label: "Effects" },
    { scope: "textContent", label: "Text content" },
    { scope: "fontWeight", label: "Font weight" },
    { scope: "fontSize", label: "Font size" },
    { scope: "lineHeight", label: "Line height" },
    { scope: "letterSpacing", label: "Letter spacing" },
    { scope: "paragraphSpacing", label: "Paragraph spacing" },
    { scope: "paragraphIndent", label: "Paragraph indent" },
  ],
  string: [
    { scope: "textContent", label: "Text content" },
    { scope: "fontFamily", label: "Font family" },
    { scope: "fontStyle", label: "Font weight or style" },
  ],
  boolean: [],
};

/**
 * Scopes after toggling `scope` in the Scope tab: "Show in all supported properties" stands for
 * every option (unticking it leaves none: `[]`, offered nowhere); ticking every option is "all"
 * again; Fill stands for its three children (all three ticked is Fill).
 */
export function toggleScope(type: VariableType, current: readonly VariableScope[], scope: VariableScope, on: boolean): VariableScope[] {
  if (scope === "allScopes") return on ? ["allScopes"] : [];
  const options = SCOPE_OPTIONS[type];
  const leaves = options.filter((o) => o.scope !== "allFills").map((o) => o.scope);
  const ticked = new Set(leaves.filter((s) => scopeChecked(current, s)));
  for (const s of scope === "allFills" ? FILLS : [scope]) {
    if (on) ticked.add(s);
    else ticked.delete(s);
  }
  if (leaves.every((s) => ticked.has(s))) return ["allScopes"];
  const allFills = FILLS.every((f) => ticked.has(f));
  const out: VariableScope[] = [];
  for (const o of options) {
    if (o.scope === "allFills") {
      if (allFills) out.push("allFills");
    } else if (ticked.has(o.scope) && !(allFills && FILLS.includes(o.scope))) out.push(o.scope);
  }
  return out;
}

const FILLS: readonly VariableScope[] = ["frameFill", "shapeFill", "textFill"];

/** Whether an option shows ticked for `scopes`. */
export function scopeChecked(scopes: readonly VariableScope[], scope: VariableScope): boolean {
  if (scopes.includes("allScopes")) return true;
  if (scopes.includes(scope)) return true;
  return FILLS.includes(scope) && scopes.includes("allFills");
}

/* ---------- Values ---------- */

const hex2 = (v: number) =>
  Math.round(Math.min(1, Math.max(0, v)) * 255)
    .toString(16)
    .padStart(2, "0")
    .toUpperCase();

/** "1473E6" (no #), as Figma's value cells show colours; the alpha is shown apart. */
export function colorHex(c: Color): string {
  return `${hex2(c.r)}${hex2(c.g)}${hex2(c.b)}`;
}

/** A literal as the table shows it. */
export function formatValue(v: VariableValue | undefined): string {
  if (v === undefined) return "";
  if (isAlias(v)) return "";
  if (isColor(v)) return colorHex(v);
  if (typeof v === "number") return String(Math.round(v * 100) / 100);
  if (typeof v === "boolean") return v ? "True" : "False";
  return v;
}

/** A name not taken by `taken`: `base`, then `base 2`, `base 3`… (Figma's defaults). */
export function freshName(base: string, taken: Iterable<string>): string {
  const set = new Set(taken);
  if (!set.has(base)) return base;
  for (let i = 2; ; i++) if (!set.has(`${base} ${i}`)) return `${base} ${i}`;
}

/** Whether `q` matches a variable by name, group or (literal) value, case-insensitively. */
export function matchesSearch(doc: DocMirror, v: Node, q: string, modes: readonly VariableMode[]): boolean {
  const s = q.trim().toLowerCase();
  if (!s) return true;
  if (v.name.toLowerCase().includes(s)) return true;
  for (const m of modes) {
    const value = v.variable?.valuesByMode[m.modeId];
    if (isAlias(value)) {
      if (doc.get(value.id)?.name.toLowerCase().includes(s)) return true;
    } else if (formatValue(value).toLowerCase().includes(s)) return true;
  }
  return false;
}
