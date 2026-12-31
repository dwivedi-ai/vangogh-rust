import { isToolId, type ToolId } from "./tools";
import quickEdit from "./sets/quick-edit.json";
import design from "./sets/design.json";
import review from "./sets/review.json";

type ToolbarGroup =
  | { kind: "single"; items: [ToolId]; accent?: "ai" }
  | { kind: "dropdown"; label: string; items: ToolId[] }
  | { kind: "overflow"; label: string; items: ToolId[] }
  | { kind: "separator" };

export interface ToolbarSet {
  id: string;
  name: string;
  description: string;
  groups: ToolbarGroup[];
}

type ParseResult = { ok: true; set: ToolbarSet } | { ok: false; errors: string[] };

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

/** Validate an untrusted toolbar-set JSON (project or user config). Never throws. */
export function parseToolbarSet(raw: unknown): ParseResult {
  const errors: string[] = [];
  if (!isObj(raw)) return { ok: false, errors: ["Toolbar set must be an object"] };
  const { id, name, description, groups } = raw;
  if (typeof id !== "string" || !/^[a-z0-9][a-z0-9-]*$/.test(id)) errors.push("`id` must be a kebab-case string");
  if (typeof name !== "string" || !name.trim()) errors.push("`name` must be a non-empty string");
  if (!Array.isArray(groups) || groups.length === 0) {
    errors.push("`groups` must be a non-empty array");
    return { ok: false, errors };
  }
  const seen = new Set<string>();
  const out: ToolbarGroup[] = [];
  groups.forEach((g, i) => {
    const at = `groups[${i}]`;
    if (!isObj(g)) {
      errors.push(`${at} must be an object`);
      return;
    }
    if (g.kind === "separator") {
      out.push({ kind: "separator" });
      return;
    }
    if (g.kind !== "single" && g.kind !== "dropdown" && g.kind !== "overflow") {
      errors.push(`${at}.kind must be single, dropdown, overflow or separator`);
      return;
    }
    if (!Array.isArray(g.items) || g.items.length === 0) {
      errors.push(`${at}.items must be a non-empty array`);
      return;
    }
    const items: ToolId[] = [];
    for (const it of g.items) {
      if (!isToolId(it)) errors.push(`${at}: unknown tool "${String(it)}"`);
      else if (seen.has(it)) errors.push(`${at}: tool "${it}" appears more than once in the set`);
      else {
        seen.add(it);
        items.push(it);
      }
    }
    if (g.kind === "single") {
      if (g.items.length !== 1) errors.push(`${at}: a single group holds exactly one tool`);
      if (items[0]) out.push({ kind: "single", items: [items[0]], accent: g.accent === "ai" ? "ai" : undefined });
    } else {
      const label = typeof g.label === "string" && g.label.trim() ? g.label : "Tools";
      if (items.length) out.push({ kind: g.kind, label, items });
    }
  });
  if (errors.length) return { ok: false, errors };
  return { ok: true, set: { id: id as string, name: name as string, description: typeof description === "string" ? description : "", groups: out } };
}

const BUILT_IN = [quickEdit, design, review];

export function listToolbarSets(): ToolbarSet[] {
  return BUILT_IN.map((raw) => {
    const r = parseToolbarSet(raw);
    if (!r.ok) throw new Error(`Built-in toolbar set is invalid: ${r.errors.join("; ")}`);
    return r.set;
  });
}

export const DEFAULT_TOOLBAR_SET = "quick-edit";

/** Built-in sets plus the user's custom ones (raw JSON; invalid or clashing ids are skipped). */
export function allToolbarSets(custom: readonly string[] = []): { set: ToolbarSet; custom: boolean }[] {
  const out = listToolbarSets().map((set) => ({ set, custom: false }));
  for (const text of custom) {
    let raw: unknown;
    try {
      raw = JSON.parse(text);
    } catch {
      continue;
    }
    const r = parseToolbarSet(raw);
    if (r.ok && !out.some((s) => s.set.id === r.set.id)) out.push({ set: r.set, custom: true });
  }
  return out;
}

export function getToolbarSet(id: string, custom: readonly string[] = []): ToolbarSet {
  const sets = allToolbarSets(custom);
  return (sets.find((s) => s.set.id === id) ?? sets[0]!).set;
}

/** Validate custom set JSON text for the editor: the set, or what's wrong (incl. id clashes). */
export function checkCustomSet(text: string, otherIds: readonly string[]): ParseResult {
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch (e) {
    return { ok: false, errors: [`Not valid JSON: ${(e as Error).message}`] };
  }
  const r = parseToolbarSet(raw);
  if (r.ok && otherIds.includes(r.set.id)) return { ok: false, errors: [`\`id\` "${r.set.id}" is already used by another set`] };
  return r;
}

/** A custom copy of a set: a fresh id and name, ready to edit. */
export function customCopy(set: ToolbarSet, takenIds: readonly string[]): string {
  let n = 1;
  let id = `${set.id}-custom`;
  while (takenIds.includes(id)) id = `${set.id}-custom-${++n}`;
  const groups = set.groups.map((g) => (g.kind === "single" && !g.accent ? { kind: g.kind, items: g.items } : g));
  // One group per line, like the built-in files: easy to reorder and edit by hand.
  const head = { id, name: `${set.name} (custom)${n > 1 ? ` ${n}` : ""}`, description: set.description };
  const fields = Object.entries(head).map(([k, v]) => `  ${JSON.stringify(k)}: ${JSON.stringify(v)},`);
  const lines = groups.map((g, i) => `    ${JSON.stringify(g).replace(/":/g, '": ').replace(/,"/g, ', "')}${i < groups.length - 1 ? "," : ""}`);
  return ["{", ...fields, '  "groups": [', ...lines, "  ]", "}"].join("\n");
}

/** Every tool reachable from a set, with its shortcut — used to bind keys. */
export function toolsInSet(set: ToolbarSet): ToolId[] {
  return set.groups.flatMap((g) => (g.kind === "separator" ? [] : g.items));
}
