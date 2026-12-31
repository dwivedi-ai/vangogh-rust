import type { NodeId } from "@vangogh/engine";
import { toast } from "@vangogh/ui";
import { create } from "zustand";
import { fitSelection } from "../canvas/viewport";
import { inOneStep, run, selectedIds } from "../doc/actions";
import { docSnapshot } from "../doc/useFileSync";
import { asSystem } from "../doc/selectionSteps";
import { useEditor } from "../store";

/*
 * Components and instances from the editor (Figma § 1–2): Create component (⌥⌘K), Create
 * multiple components, Create component set, Detach instance (⌥⌘B), Go to main component
 * (⌃⌥⌘K) with Return to instance, Reset changes, Push changes to main, Restore component. Each
 * is one registered command (one undo step), or one step of several.
 */

const doc = () => docSnapshot().doc;

/** Select what a command made (part of its step, not a selection step of its own). */
function selectResult(ids: readonly NodeId[] | null | undefined) {
  if (ids?.length) asSystem(() => useEditor.getState().select([...ids]));
}

/** ⌥⌘K: the selection as one main component (a frame or group in place; anything else wrapped). */
export async function createComponent(): Promise<void> {
  const ids = selectedIds();
  if (!ids.length) return;
  const res = await run({ command: "component.create", args: { ids } });
  selectResult(res?.select);
}

/** Create multiple components: each selected layer its own main. */
export async function createMultipleComponents(): Promise<void> {
  const ids = selectedIds();
  if (!ids.length) return;
  const res = await run({ command: "component.createMultiple", args: { ids } });
  selectResult(res?.select);
}

/** Create component set (≥ 2 frames): each becomes a main, then they combine as variants — one step. */
export async function createComponentSet(): Promise<void> {
  const ids = selectedIds();
  if (ids.length < 2) return;
  const set = await inOneStep(async (group) => {
    const d = doc();
    const mains = ids.every((id) => d?.get(id)?.kind === "component")
      ? ids
      : ((await run({ command: "component.createMultiple", args: { ids } }, { undoGroup: group }))?.select ?? []);
    if (mains.length < 2) return null;
    return (await run({ command: "componentSet.combineAsVariants", args: { ids: mains } }, { undoGroup: group }))?.select ?? null;
  });
  selectResult(set ?? undefined);
}

/** The selected instances (Detach applies to them). */
function selectedInstances(): NodeId[] {
  const d = doc();
  return d ? useEditor.getState().selection.filter((id) => d.get(id)?.kind === "instance") : [];
}

/** ⌥⌘B: the selected instances become frames that look the same (nested instances stay instances). */
export async function detachInstances(ids: readonly NodeId[] = selectedInstances()): Promise<void> {
  if (!ids.length) return;
  const res = await run({ command: "instance.detach", args: { ids: [...ids] } });
  selectResult(res?.select);
}

export const resetChanges = (ids: readonly NodeId[], units?: readonly string[]) =>
  run({ command: "instance.resetOverrides", args: { ids: [...ids], ...(units ? { units: [...units] } : {}) } });

export const pushToMain = (id: NodeId) => run({ command: "instance.pushToMain", args: { id } });

export async function restoreComponent(id: NodeId): Promise<void> {
  const res = await run({ command: "component.restore", args: { id } });
  if (res) toast({ tone: "success", title: "Main component restored", description: "It's next to the instance; every instance of it is linked again." });
}

/** Where Go to main component leads from `id` (Rust `Doc::go_to_main`): an instance's main, a copied layer's source; null when gone. */
export function mainOf(id: NodeId): NodeId | null {
  const d = doc();
  const n = d?.get(id);
  if (!d || !n) return null;
  const target = n.instance ? n.instance.componentId : (n.instanceSource?.at(-1) ?? null);
  return target && d.get(target) ? target : null;
}

/** The "Return to instance" pill after Go to main component (Figma): where to go back to. */
export const useReturnTo = create<{ from: NodeId[] | null; set: (from: NodeId[] | null) => void }>((set) => ({
  from: null,
  set: (from) => set({ from }),
}));

/** Show `ids` (on their page), zoomed to. */
function reveal(ids: NodeId[]) {
  const d = doc();
  const page = d?.pageOf(ids[0]!);
  const ed = useEditor.getState();
  if (page && page !== ed.pageId) ed.setPage(page);
  useEditor.getState().select(ids);
  fitSelection();
}

/** ⌃⌥⌘K: select the main component (or the layer a copy comes from) and zoom to it; Return to instance comes back. */
export function goToMain(id: NodeId | undefined = useEditor.getState().selection[0]): void {
  if (!id) return;
  const target = mainOf(id);
  if (!target) {
    toast({ title: "The main component is missing", description: "It was deleted. Restore it from the instance's panel." });
    return;
  }
  useReturnTo.getState().set([...useEditor.getState().selection]);
  reveal([target]);
}

export function returnToInstance(): void {
  const from = useReturnTo.getState().from?.filter((id) => doc()?.get(id));
  useReturnTo.getState().set(null);
  if (from?.length) reveal(from);
}

/** Readable names of override units (Reset ▸ menu). */
const UNIT_LABEL: Record<string, string> = {
  fills: "fill",
  strokes: "stroke",
  strokeWeight: "stroke weight",
  strokeStyle: "stroke",
  effects: "effects",
  opacity: "opacity",
  visible: "visibility",
  cornerRadius: "corner radius",
  blendMode: "blend mode",
  layoutGrids: "layout guides",
  "text.characters": "text",
  "text.fontFamily": "font",
  "text.fontWeight": "font weight",
  "text.fontSize": "font size",
  "text.lineHeight": "line height",
  "text.letterSpacing": "letter spacing",
  "instance.componentProperties": "properties",
  "instance.componentId": "instance swap",
  styles: "styles",
  boundVariables: "variables",
  explicitVariableModes: "variable modes",
};

export function unitLabel(unit: string): string {
  if (UNIT_LABEL[unit]) return UNIT_LABEL[unit];
  const last = unit.split(".").at(-1)!;
  return last.replace(/([A-Z])/g, " $1").toLowerCase();
}

/** ⇧⌘S: the selected layers of one main become a slot (a frame in place, else wrapped in a new one). */
export async function convertToSlot(): Promise<void> {
  const d = doc();
  const ids = selectedIds();
  if (!d || !ids.length) return;
  const inMain = ids.every((id) => {
    for (const a of d.ancestors(id)) {
      const k = d.get(a)?.kind;
      if (k === "component") return true;
      if (k === "instance") return false;
    }
    return false;
  });
  if (!inMain) {
    toast({ title: "Slots are made inside a main component", description: "Select a frame (or layers) inside a main, then convert it to a slot." });
    return;
  }
  await run({ command: "component.convertToSlot", args: { ids } });
}

/** Add variant: a copy of a variant (or a set's last one; a lone main becomes a set). */
export async function addVariant(id: NodeId): Promise<void> {
  const res = await run({ command: "variant.add", args: { id } });
  selectResult(res?.select);
}
