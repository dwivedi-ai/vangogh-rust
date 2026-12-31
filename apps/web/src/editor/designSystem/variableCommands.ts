import type { NodeId, VariableScope, VariableType, VariableValue } from "@vangogh/engine";
import { run, runAsOneStep } from "../doc/actions";
import type { Command } from "../doc/commands";
import { docSnapshot } from "../doc/useFileSync";
import { collectionOf, freshName, groupKey, groupOf, inGroup, isAlias, leafOf, resolveValue, variablesOf } from "./variables";

/*
 * The Local variables view's edits, each one registered command (one undo step), or several
 * as one step (`runAsOneStep`) where Figma's action is one: renaming a group renames its
 * variables, duplicating a selection duplicates each.
 */

const doc = () => docSnapshot().doc;

/** A new variable of `type` in `collection` (null: the file's first, or a new "Collection"), inside `group`. Its id. */
export async function createVariable(collection: NodeId | null, type: VariableType, group = ""): Promise<NodeId | null> {
  const d = doc();
  const taken = d && collection ? variablesOf(d, collection).map((v) => v.name) : [];
  const base = { color: "Color", float: "Number", string: "String", boolean: "Boolean" }[type];
  const name = group ? freshName(`${group}/${base}`, taken) : undefined;
  const res = await run({ command: "variable.create", args: { ...(collection ? { collection } : {}), type, ...(name ? { name } : {}) } });
  return res?.select?.[0] ?? null;
}

export async function createCollection(): Promise<NodeId | null> {
  const res = await run({ command: "variable.createCollection", args: {} });
  return res?.select?.[0] ?? null;
}

export const renameCollection = (id: NodeId, name: string) => run({ command: "variable.renameCollection", args: { id, name } });
export const deleteCollection = (id: NodeId) => run({ command: "variable.deleteCollection", args: { id } });
export const renameVariable = (id: NodeId, name: string) => run({ command: "variable.rename", args: { id, name } });
export const deleteVariables = (ids: readonly NodeId[]) => run({ command: "variable.delete", args: { ids: [...ids] } });

/** Set one mode's value (`mode` undefined: every mode); `mergeKey` folds a burst (arrow keys, picker drags) into one step. */
export const setValue = (id: NodeId, mode: NodeId | undefined, value: VariableValue, mergeKey?: string) =>
  run({ command: "variable.setValue", args: { id, ...(mode ? { mode } : {}), value } }, mergeKey ? { mergeKey } : {});

export const setAlias = (id: NodeId, mode: NodeId, target: NodeId) => setValue(id, mode, { type: "variableAlias", id: target });

/** Detach alias (Figma): the value becomes what the alias resolves to now, as a literal. */
export function detachAlias(id: NodeId, mode: NodeId): void {
  const d = doc();
  const v = d?.get(id)?.variable?.valuesByMode[mode];
  if (!d || !isAlias(v)) return;
  const literal = resolveValue(d, v.id);
  if (literal !== undefined) void setValue(id, mode, literal);
}

export const setDescription = (id: NodeId, description: string) => run({ command: "variable.setDescription", args: { id, description } });
export const setScopes = (ids: readonly NodeId[], scopes: VariableScope[]) => run({ command: "variable.setScopes", args: { ids: [...ids], scopes } });
export const setHidden = (ids: readonly NodeId[], hidden: boolean) => run({ command: "variable.setHidden", args: { ids: [...ids], hidden } });

/** One platform's code syntax ("" removes it). */
export const setCodeSyntax = (id: NodeId, platform: "web" | "android" | "ios", value: string) =>
  run({ command: "variable.setCodeSyntax", args: { id, [platform]: value } });

export async function addMode(collection: NodeId, copyFrom?: NodeId): Promise<NodeId | null> {
  const before = new Set(doc()?.get(collection)?.variableCollection?.modes.map((m) => m.modeId));
  const res = await run({ command: "variable.addMode", args: { collection, ...(copyFrom ? { copyFrom } : {}) } });
  if (!res) return null;
  return doc()?.get(collection)?.variableCollection?.modes.find((m) => !before.has(m.modeId))?.modeId ?? null;
}

export const renameMode = (collection: NodeId, mode: NodeId, name: string) => run({ command: "variable.renameMode", args: { collection, mode, name } });
export const removeMode = (collection: NodeId, mode: NodeId) => run({ command: "variable.removeMode", args: { collection, mode } });
export const setDefaultMode = (collection: NodeId, mode: NodeId) => run({ command: "variable.setDefaultMode", args: { collection, mode } });

/** ⇧↵ (Figma's Duplicate): a copy of each variable, values, aliases and settings included, named "<name> 2"… One undo step. Their ids. */
export async function duplicateVariables(ids: readonly NodeId[]): Promise<NodeId[]> {
  const d = doc();
  if (!d) return [];
  const commands: Command[] = [];
  const takenBy = new Map<NodeId, string[]>();
  for (const id of ids) {
    const n = d.get(id);
    const col = collectionOf(d, id);
    if (!n?.variable || !col) continue;
    const taken = takenBy.get(col.id) ?? variablesOf(d, col.id).map((v) => v.name);
    const name = freshName(n.name, taken);
    takenBy.set(col.id, [...taken, name]);
    commands.push({
      command: "variable.create",
      args: { collection: col.id, name, type: n.variable.resolvedType, values: n.variable.valuesByMode, description: n.variable.description ?? "", scopes: n.variable.scopes },
    });
  }
  return (await runAsOneStep(commands)).flatMap((r) => r.select ?? []);
}

/** Rename a group (`path` → `to`), moving every variable inside it and its subgroups. One undo step. */
export async function renameGroup(collection: NodeId, path: string, to: string): Promise<void> {
  const d = doc();
  if (!d || path === to) return;
  const commands = variablesOf(d, collection)
    .filter((v) => inGroup(v.name, path))
    .map((v): Command => ({ command: "variable.rename", args: { id: v.id, name: to + v.name.slice(path.length) } }));
  await runAsOneStep(commands);
}

/** Ungroup (Figma): the group's contents move up one level. One undo step. */
export async function ungroup(collection: NodeId, path: string): Promise<void> {
  const parent = groupOf(path).join("/");
  const d = doc();
  if (!d) return;
  const commands = variablesOf(d, collection)
    .filter((v) => inGroup(v.name, path))
    .map((v): Command => ({ command: "variable.rename", args: { id: v.id, name: (parent ? `${parent}/` : "") + v.name.slice(path.length + 1) } }));
  await runAsOneStep(commands);
}

export function deleteGroup(collection: NodeId, path: string): void {
  const d = doc();
  if (!d) return;
  const ids = variablesOf(d, collection).filter((v) => inGroup(v.name, path)).map((v) => v.id);
  if (ids.length) void deleteVariables(ids);
}

/** New group with selection (Figma): the variables move into a new group ("Group", "Group 2"…) beside the first one's. Its path. */
export async function groupSelection(collection: NodeId, ids: readonly NodeId[]): Promise<string | null> {
  const d = doc();
  if (!d || !ids.length) return null;
  const first = d.get(ids[0]!);
  if (!first) return null;
  const parent = groupOf(first.name).join("/");
  const groups = new Set(variablesOf(d, collection).flatMap((v) => (inGroup(v.name, parent) ? [groupOf(v.name.slice(parent ? parent.length + 1 : 0)).join("/")] : [])));
  const name = freshName("Group", [...groups].map((g) => g.split("/")[0]!));
  const path = parent ? `${parent}/${name}` : name;
  await runAsOneStep(ids.map((id): Command => ({ command: "variable.rename", args: { id, name: `${path}/${leafOf(d.get(id)!.name)}` } })));
  return path;
}

/** Drag a mode column (Figma): the modes in their new order; the left-most is the default. */
export const reorderModes = (collection: NodeId, modes: readonly NodeId[]) => run({ command: "variable.reorderModes", args: { collection, modes: [...modes] } });

/**
 * The `variable.reorder` steps turning order `current` into `final` (the same ids, where only
 * `moving` change places): one per moving variable, each put just before its successor in
 * `final`, last first, so every successor is already where it ends.
 */
export function reorderSteps(current: readonly NodeId[], final: readonly NodeId[], moving: readonly NodeId[]): { id: NodeId; position: number }[] {
  const order = [...current];
  const steps: { id: NodeId; position: number }[] = [];
  for (let j = final.length - 1; j >= 0; j--) {
    const id = final[j]!;
    if (!moving.includes(id)) continue;
    const was = order.indexOf(id);
    order.splice(was, 1);
    const next = final[j + 1];
    const position = next === undefined ? order.length : order.indexOf(next);
    order.splice(position, 0, id);
    // A step that changes nothing is refused (no_op), and would fail the whole step.
    if (position !== was) steps.push({ id, position });
  }
  return steps;
}

/**
 * Drag variable rows (Figma): `ids` move (in their current order) next to `target`, into its
 * group — renamed there when they come from another one. One undo step.
 */
export async function moveVariables(collection: NodeId, ids: readonly NodeId[], target: NodeId, side: "before" | "after"): Promise<void> {
  const d = doc();
  const to = d?.get(target);
  if (!d || !to || ids.includes(target)) return;
  const all = variablesOf(d, collection);
  const moving = all.filter((v) => ids.includes(v.id));
  const group = groupKey(to.name);
  const taken = all.filter((v) => !ids.includes(v.id)).map((v) => v.name);
  const commands: Command[] = [];
  for (const v of moving) {
    if (groupKey(v.name) === group) continue;
    const name = freshName(group ? `${group}/${leafOf(v.name)}` : leafOf(v.name), taken);
    taken.push(name);
    commands.push({ command: "variable.rename", args: { id: v.id, name } });
  }
  const rest = all.filter((v) => !ids.includes(v.id)).map((v) => v.id);
  const at = rest.indexOf(target) + (side === "after" ? 1 : 0);
  const final = [...rest.slice(0, at), ...moving.map((v) => v.id), ...rest.slice(at)];
  for (const s of reorderSteps(all.map((v) => v.id), final, ids)) commands.push({ command: "variable.reorder", args: s });
  if (commands.length) await runAsOneStep(commands);
}
