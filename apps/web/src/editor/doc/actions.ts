import type { BooleanOperation, ExecResult, Node, NodeId } from "@vangogh/engine";
import { frameLike, inInstance } from "./kinds";
import { shortcutLabel, toast } from "@vangogh/ui";
import { effectiveChord } from "../../lib/keymap";
import { CHORDS } from "../../lib/shortcuts";
import type { DeviceType, ScreenDeviceType } from "../inspector/devices";
import { useApp } from "../../state/app";
import { useEditor } from "../store";
import { say } from "../messages";
import {
  alignCommand, duplicateCommand, nudgeDelta, reorderCommand, translateCommand, type AlignEdge, type Command, type ReorderDirection,
} from "./commands";
import { parentDelta, rotationDegrees, selectionBounds, translated, type NodeOverride, type SceneDoc } from "./geometry";
import { usePreview } from "./preview";
import { canCombine, childrenSelection, parentSelection, siblingSelection, topLevelIds } from "./selection";
import { flowDrag, flowStepCommand } from "./reorder";
import { activeSession, activitySnapshot, docSnapshot, sameItems } from "./useFileSync";
import { POINT_EDITABLE } from "./vector";
import { inSuggestion, shownDoc, useScene } from "./scene";
import { exec, run, serial } from "./commandSession";
import type { FileSession } from "./session";
import { acquireUndoGroup, beginUndoGroup, endUndoGroup } from "./undoGroups";

// The editor imports one actions API. Session dispatch and undo state stay independent of the tools.
export { discardUndoGroup, exec, fileGuard, redo, run, serial, undo, undoAction } from "./commandSession";
export { beginUndoGroup, endUndoGroup, inOneStep } from "./undoGroups";

/* ---------- Selection-based actions ---------- */

/** The selection reduced to existing, outermost layers. */
export function selectedIds(): NodeId[] {
  return outermost(docSnapshot().doc);
}

/** The selection reduced to the outermost layers in `doc` (null: none). */
function outermost(doc: SceneDoc | null): NodeId[] {
  return doc ? topLevelIds(doc, useEditor.getState().selection.filter((id) => doc.get(id))) : [];
}

let lastInstanceHint = 0;

/**
 * Layers inside an instance keep the place, size and existence its main component gives them
 * (Figma): moving, resizing or deleting them is refused. True (with one quiet hint now and then)
 * when `ids` include such a layer.
 */
export function heldByInstance(ids: readonly NodeId[]): boolean {
  const doc = docSnapshot().doc;
  if (!doc || !ids.some((id) => inInstance(doc.get(id)))) return false;
  if (Date.now() - lastInstanceHint > 4000) {
    lastInstanceHint = Date.now();
    toast({ title: "This layer is part of an instance", description: `Its main component sets where it is. Change it there, hide it here, or detach the instance (${shortcutLabel("Mod+Alt+B")}).` });
  }
  return true;
}

/**
 * Moving, resizing, deleting or typing in a layer the suggestion holds waits for that part to be
 * accepted. True, with a word on the status line saying so, when `ids` include such a layer.
 */
export function heldBySuggestion(ids: readonly NodeId[]): boolean {
  const s = useScene.getState().suggestion;
  if (!s || !ids.some(inSuggestion)) return false;
  const waiting = activitySnapshot().runs.get(s.runId)?.info.status === "awaitingReview";
  const review = () => {
    const editor = useEditor.getState();
    editor.setReviewRun(s.runId);
    editor.setReviewPanel(true);
  };
  say(
    waiting
      ? { tone: "info", text: "This is part of the AI suggestion. Accept it in Review to edit it.", action: { label: "Review", run: review } }
      : { tone: "info", text: "This is part of the AI suggestion. You can accept it when the run finishes." },
  );
  return true;
}

export function deleteSelection(): void {
  const ids = selectedIds();
  if (!ids.length || heldByInstance(ids) || heldBySuggestion(useEditor.getState().selection)) return;
  useEditor.getState().select([]);
  void run({ command: "node.delete", args: { ids } });
}

/**
 * The latest copies made by ⌘D or ⌥-drag, and the layers they were copied from: smart duplicate
 * (Figma) repeats the offset between them.
 */
type Duplicate = { originals: NodeId[]; copies: NodeId[]; placed?: { x: number; y: number } | null };
const duplicates = new WeakMap<FileSession, Duplicate | null>();

function lastDuplicate() {
  const session = activeSession();
  return session ? duplicates.get(session) ?? null : null;
}

/** Remember a duplicate (⌥-drag, ⌘D) for smart duplicate. */
export function rememberDuplicate(originals: readonly NodeId[], copies: readonly NodeId[] | null | undefined, automatic = false): void {
  const session = activeSession();
  if (!session) return;
  const doc = automatic ? docSnapshot().doc : null;
  const placed = doc && copies ? selectionBounds(doc, copies) : null;
  duplicates.set(session, copies?.length === originals.length ? { originals: [...originals], copies: [...copies], placed } : null);
}

/**
 * The step ⌘D repeats when the selection is the latest copies (Figma's smart duplicate: ⌥-drag a
 * copy, or ⌘D then move or rotate the copy, and each ⌘D continues): where the copies now are
 * relative to their originals (by their centers, so a rotation doesn't skew it), and how much
 * more they are turned (`degrees`, only when every copy turned the same). Null for any other
 * selection, when the originals are gone, or when nothing changed.
 */
export function smartDuplicateOffset(doc: SceneDoc, selection: readonly NodeId[], last = lastDuplicate()): { dx: number; dy: number; degrees?: number } | null {
  if (!last || !sameItems(last.copies, selection)) return null;
  if (last.originals.some((id) => !doc.get(id))) return null;
  const from = selectionBounds(doc, last.originals);
  const to = selectionBounds(doc, last.copies.filter((id) => doc.get(id)));
  if (!from || !to) return null;
  const dx = Math.round(to.x + to.w / 2 - (from.x + from.w / 2));
  const dy = Math.round(to.y + to.h / 2 - (from.y + from.h / 2));
  const turns = last.copies.map((c, i) => {
    const d = rotationDegrees(doc.get(c)!.transform) - rotationDegrees(doc.get(last.originals[i]!)!.transform);
    return Math.round((((d + 540) % 360) - 180) * 100) / 100;
  });
  const degrees = turns.every((t) => t === turns[0]) ? turns[0]! : 0;
  // Only repeat a user step. An untouched automatic copy should search for free space again.
  if (!degrees && ((!dx && !dy) || (last.placed?.x === to.x && last.placed.y === to.y))) return null;
  return degrees ? { dx, dy, degrees } : { dx, dy };
}

export const duplicateSelection = serial(async (): Promise<void> => {
  // ⌘D pressed again before the last one landed duplicates its copies (now selected), not the
  // same layers twice.
  const session = activeSession();
  await session?.whenIdle();
  if (session !== activeSession()) return;
  const doc = docSnapshot().doc;
  if (!doc) return;
  const ids = selectedIds();
  const nodes = ids.map((id) => doc.get(id)!);
  const smart = smartDuplicateOffset(doc, ids);
  const cmd: Command | null = smart ? { command: "node.duplicate", args: { ids, dx: smart.dx, dy: smart.dy } } : duplicateCommand(nodes, (n) => doc.isScreen(n.id));
  // A repeated rotation step turns the new copies too, in the same undo step.
  const group = smart?.degrees ? beginUndoGroup("duplicate") : undefined;
  try {
    const r = await run(cmd, { select: true, undoGroup: group });
    if (!r || session !== activeSession()) return;
    if (smart?.degrees && r.select?.length) await run({ command: "node.rotate", args: { ids: r.select, degrees: smart.degrees } }, { undoGroup: group });
    if (session === activeSession()) rememberDuplicate(ids, r.select, cmd?.args.beside === true);
  } finally {
    if (group) endUndoGroup(group);
  }
});

/** Run an operation on the selection and select the resulting layers. */
function replaceSelection({ command, ids = selectedIds() }: { command: string; ids?: NodeId[] }): void {
  if (ids.length) void exec(command, { ids }, { select: true });
}

export const groupSelection = () => replaceSelection({ command: "node.group" });
export const frameSelection = () => replaceSelection({ command: "node.frame" });

/** Whether the layers can go into a new section (Figma: they share a page or section as parent). */
export function canWrapInSection(doc: SceneDoc, ids: readonly NodeId[]): boolean {
  const parent = ids.length ? doc.get(ids[0]!)?.parent : undefined;
  const kind = parent ? doc.get(parent)?.kind : undefined;
  return (kind === "page" || kind === "section") && ids.every((id) => doc.get(id)?.parent === parent);
}

/** ⌘S / Wrap in new section (Figma, UF2.33): a section around the selection, 10 × Big nudge around it. */
export function wrapInSection(): void {
  const doc = docSnapshot().doc;
  const ids = selectedIds();
  if (!doc || !canWrapInSection(doc, ids)) return;
  void run({ command: "section.create", args: { ids, padding: 10 * useApp.getState().nudge.big } }, { select: true });
}

/** ⇧A: auto layout on the selected frame, or the selection wrapped in a new auto-layout frame. */
export function addAutoLayoutSelection(): void {
  const ids = selectedIds();
  if (!ids.length) return;
  const doc = docSnapshot().doc;
  // Frames that already have it stay as they are (Figma); add it to the rest.
  const todo = ids.filter((id) => !(frameLike(doc?.get(id)) && doc?.get(id)?.autoLayout));
  replaceSelection({ command: "autoLayout.add", ids: todo });
}

/** ⌥⇧A: remove auto layout from the selected frames. */
export function removeAutoLayoutSelection(): void {
  const doc = docSnapshot().doc;
  const ids = selectedIds().filter((id) => doc?.get(id)?.autoLayout);
  if (!ids.length) return;
  void run({ command: "autoLayout.remove", args: { ids } });
}

/*
 * Actions that can't apply to the selection do nothing, with no toast (Figma, UF2.14 / P28); the
 * menus disable them through the `can…` predicates below.
 */

const ungroupable = (doc: SceneDoc, ids: readonly NodeId[]) => ids.filter((id) => doc.get(id)?.kind === "group" || doc.get(id)?.kind === "booleanOp");
const stroked = (doc: SceneDoc, ids: readonly NodeId[]) => ids.filter((id) => doc.get(id)?.strokes.some((p) => p.visible));

/** Whether each selection-dependent action applies to `ids` (for menus). */
export function selectionAbilities(doc: SceneDoc, ids: readonly NodeId[]) {
  return {
    ungroup: ungroupable(doc, ids).length > 0,
    flatten: ids.length > 0 && !(ids.length === 1 && doc.get(ids[0]!)?.kind === "vector"),
    boolean: ids.length > 0 && (ids.every((id) => doc.get(id)?.kind === "booleanOp") || canCombine(doc, ids)),
    outline: stroked(doc, ids).length > 0,
    distribute: ids.length >= 3,
    tidy: ids.length >= 2,
    wrapSection: canWrapInSection(doc, ids),
  };
}

export function ungroupSelection(): void {
  const doc = docSnapshot().doc;
  const ids = doc ? ungroupable(doc, selectedIds()) : [];
  replaceSelection({ command: "node.ungroup", ids });
}

/** ⌘E: turn the selected shapes into one vector (a single shape keeps its id; P3.1). */
export function flattenSelection(): void {
  const doc = docSnapshot().doc;
  const ids = selectedIds();
  if (!doc || !ids.length) return;
  if (ids.length === 1 && doc.get(ids[0]!)?.kind === "vector") return;
  void run({ command: "node.flatten", args: { ids } }, { select: true });
}

/**
 * ⌥⇧U / ⌥⇧S / ⌥⇧I / ⌥⇧E: combine the selected shapes into a boolean group, or switch the
 * operation of selected boolean groups (Figma).
 */
export function booleanSelection(op: BooleanOperation): void {
  const doc = docSnapshot().doc;
  const ids = selectedIds();
  if (!doc || !ids.length) return;
  if (ids.every((id) => doc.get(id)?.kind === "booleanOp")) {
    void run({ command: "boolean.setOp", args: { ids, op } });
    return;
  }
  if (!canCombine(doc, ids)) return;
  void run({ command: "boolean.create", args: { ids, op } }, { select: true });
}

/** ⌥⌘O "Outline stroke": strokes become vector shapes (Figma). */
export function outlineStrokeSelection(): void {
  const doc = docSnapshot().doc;
  const ids = doc ? stroked(doc, selectedIds()) : [];
  replaceSelection({ command: "node.outlineStroke", ids });
}

/**
 * ⌥⌘M "Use as mask" (Figma): several layers become a "Mask group" masked by the bottom one; one
 * layer toggles being a mask for the layers above it.
 */
export function maskSelection(): void {
  replaceSelection({ command: "node.useAsMask" });
}

/** Enter on one text layer edits it, on one vector edits its points (Figma); otherwise it selects children. */
export function enterSelection(): void {
  // Selecting goes by the layers drawn: a suggestion's After view while it is shown.
  const doc = shownDoc();
  const sel = useEditor.getState().selection;
  const n = sel.length === 1 ? doc?.get(sel[0]!) : undefined;
  if (n?.kind === "text" && !n.locked) {
    if (!heldBySuggestion([n.id])) useEditor.getState().setEditingText(n.id);
    return;
  }
  if (n && POINT_EDITABLE.has(n.kind) && !n.locked) {
    if (heldBySuggestion([n.id])) return;
    // Vectors, and shapes (they become vectors on the first point edit; P3.1d).
    useEditor.getState().setEditingVector(n.id);
    return;
  }
  selectChildren();
}

/** Shift+H / Shift+V: mirror the selection across its center. */
export function flipSelection(axis: "horizontal" | "vertical"): void {
  const ids = selectedIds();
  if (!ids.length) return;
  void run({ command: "node.flip", args: { ids, axis } });
}

export function reorderSelection(direction: ReorderDirection): void {
  void run(reorderCommand(selectedIds(), direction));
}

export function alignSelection(edge: AlignEdge): void {
  void run(alignCommand(selectedIds(), edge));
}

/** ⌘\\ (Figma's Show/hide UI): hide every panel and bar, with a toast saying how to bring them back. */
export function toggleUiVisibility(): void {
  const s = useEditor.getState();
  s.toggleUi();
  if (s.uiHidden) return;
  const keys = shortcutLabel(effectiveChord(CHORDS.hideUi));
  toast({ title: `Press ${keys} to show the UI again` });
}

/** Two digit presses closer than this make one value ("5","5" = 55%, "0","0" = 0%), as in Figma. */
export const OPACITY_CHAIN_MS = 500;

/**
 * The opacity (0–1) a digit key sets (Figma): 1–9 = 10–90%, 0 = 100%; a second digit within
 * `OPACITY_CHAIN_MS` makes a two-digit percentage with the first ("0","0" = 0%, "4","5" = 45%).
 * `prev` is the previous press still open for chaining (it is consumed by a chain).
 */
export function opacityForDigit(digit: number, now: number, prev: { digit: number; at: number } | null): number {
  if (prev && now - prev.at < OPACITY_CHAIN_MS) return (prev.digit * 10 + digit) / 100;
  return digit === 0 ? 1 : digit / 10;
}

let lastOpacityDigit: { digit: number; at: number } | null = null;

/** 0–9: set the selection's opacity. Each press is its own undo step. */
export function opacityKey(digit: number, now = Date.now()): void {
  const ids = selectedIds();
  if (!ids.length) return;
  const chained = !!lastOpacityDigit && now - lastOpacityDigit.at < OPACITY_CHAIN_MS;
  const opacity = opacityForDigit(digit, now, lastOpacityDigit);
  // A chain is two digits; the next press starts over.
  lastOpacityDigit = chained ? null : { digit, at: now };
  void run({ command: "node.setOpacity", args: { ids, opacity } });
}

/** ⌥/ and ⇧/ : remove every fill / stroke of the selection (Figma). */
export function removePaintsSelection(list: "fills" | "strokes"): void {
  const ids = selectedIds();
  if (!ids.length) return;
  void run({ command: "node.setPaints", args: { ids, list, paints: [] } });
}

/** ⇧X: swap each layer's fills and strokes (one undo step). A new stroke gets 1 px if it had none. */
export function swapFillStrokeSelection(): void {
  const doc = docSnapshot().doc;
  if (!doc) return;
  const nodes = selectedIds().map((id) => doc.get(id)!).filter((n) => n.kind !== "line" && (n.fills.length || n.strokes.length));
  if (!nodes.length) return;
  const group = `swap:${Date.now().toString(36)}`;
  for (const n of nodes) {
    const args: Record<string, unknown> = { ids: [n.id], fills: n.strokes, strokes: n.fills };
    if (n.fills.length && !n.strokeWeight) args.strokeWeight = 1;
    void run({ command: "node.applyStyle", args }, { undoGroup: group });
  }
}

/** Distribute (⌃⌥H / ⌃⌥V on macOS, Alt+Shift+H / V elsewhere): even gaps between 3+ layers. */
export function distributeSelection(axis: "horizontal" | "vertical"): void {
  const ids = selectedIds();
  if (ids.length < 3) return;
  void run({ command: "node.distribute", args: { ids, axis } });
}

/** ⌃⌥T: arrange 2+ layers into an even grid. */
export function tidySelection(): void {
  const ids = selectedIds();
  if (ids.length < 2) return;
  void run({ command: "node.tidy", args: { ids } });
}

/** Tab / ⇧Tab: select the next / previous sibling. False when there's nothing selected. */
export function selectSibling(dir: 1 | -1): boolean {
  const doc = shownDoc();
  const sel = outermost(doc);
  if (!doc || !sel.length) return false;
  useEditor.getState().select(siblingSelection(doc, sel, dir));
  return true;
}

function selectChildren(): void {
  const doc = shownDoc();
  const sel = outermost(doc);
  if (doc && sel.length) useEditor.getState().select(childrenSelection(doc, sel));
}

export function selectParent(): void {
  const doc = shownDoc();
  const sel = outermost(doc);
  if (doc && sel.length) useEditor.getState().select(parentSelection(doc, sel));
}

/** ⇧⌘A (Figma): the layers beside the selection (same parent) that aren't selected. */
export function inverseSelection(doc: SceneDoc, pageId: NodeId, selection: readonly NodeId[]): NodeId[] {
  const parent = selection.length ? doc.get(selection[0]!)?.parent : pageId;
  return doc.children(parent ?? pageId).filter((id) => {
    const n = doc.get(id);
    return n && n.visible && !n.locked && !selection.includes(id);
  });
}

/** What makes two layers "matching" (⌥⌘A, Figma's Select all matching layers): kind, paints and text style. */
function matchKey(n: Node): string {
  const t = n.text;
  return JSON.stringify([n.kind, n.fills, n.strokes, n.strokeWeight, t ? [t.fontFamily, t.fontWeight, t.fontSize, t.italic ?? false] : null]);
}

/** ⌥⌘A: every visible, unlocked layer on the page that matches one of the selected layers. */
export function matchingLayers(doc: SceneDoc, pageId: NodeId, selection: readonly NodeId[]): NodeId[] {
  const keys = new Set(selection.map((id) => doc.get(id)).filter((n): n is Node => !!n).map(matchKey));
  if (!keys.size) return [];
  const out: NodeId[] = [];
  const visit = (parent: NodeId) => {
    for (const id of doc.children(parent)) {
      const n = doc.get(id);
      if (!n || !n.visible || n.locked) continue;
      if (keys.has(matchKey(n))) out.push(id);
      visit(id);
    }
  };
  visit(pageId);
  return out;
}

export function selectInverse(): void {
  const doc = shownDoc();
  const { pageId, selection } = useEditor.getState();
  if (doc && pageId) useEditor.getState().select(inverseSelection(doc, pageId, selection));
}

export function selectMatching(): void {
  const doc = shownDoc();
  const { pageId, selection } = useEditor.getState();
  if (!doc || !pageId || !selection.length) return;
  useEditor.getState().select(matchingLayers(doc, pageId, selection));
}

/** ⌘A: everything next to the current selection, or every top-level layer on the page. */
export function selectAll(): void {
  const doc = shownDoc();
  const { pageId, selection } = useEditor.getState();
  if (!doc || !pageId) return;
  const parent = selection.length ? doc.get(selection[0]!)?.parent : pageId;
  const ids = doc.children(parent ?? pageId).filter((id) => {
    const n = doc.get(id);
    return n && n.visible && !n.locked;
  });
  useEditor.getState().select(ids);
}

/* ---------- Nudge (coalesced) ---------- */

// Holding an arrow key repeats faster than round trips: offsets queue up locally (shown as a
// preview) and go out as one `node.translate` per round trip. A burst — presses less than
// NUDGE_BURST_MS apart, by the client's clock — is one undo step: its commands share an undo
// group, which the server folds together however slow it is (a time-window merge on the server
// split slow bursts: one translate per round trip, round trips over the window under load).
const NUDGE_BURST_MS = 1000;
const newNudge = () => ({ ids: [] as NodeId[], queued: { dx: 0, dy: 0 }, inFlight: { dx: 0, dy: 0 }, busy: false, burst: "", lastKey: 0 });
type Nudge = ReturnType<typeof newNudge>;
const nudges = new WeakMap<FileSession, Nudge>();

function showNudgePreview(nudge: Nudge): void {
  const doc = docSnapshot().doc;
  if (!doc) return;
  const dx = nudge.queued.dx + nudge.inFlight.dx;
  const dy = nudge.queued.dy + nudge.inFlight.dy;
  if (dx === 0 && dy === 0) {
    usePreview.getState().clear(nudge.ids);
    return;
  }
  const patch: Record<NodeId, { transform: ReturnType<typeof translated> }> = {};
  for (const id of nudge.ids) {
    const n = doc.get(id);
    if (!n) continue;
    const d = parentDelta(doc, id, dx, dy);
    patch[id] = { transform: translated(n.transform, d.x, d.y) };
  }
  usePreview.getState().set(patch);
}

async function flushNudge(session: FileSession, nudge: Nudge): Promise<void> {
  if (nudge.busy) return;
  const { dx, dy } = nudge.queued;
  if (dx === 0 && dy === 0) return;
  nudge.busy = true;
  nudge.inFlight = { dx, dy };
  nudge.queued = { dx: 0, dy: 0 };
  // A burst of arrow presses is one undo step.
  await run(translateCommand(nudge.ids, dx, dy), { undoGroup: nudge.burst });
  if (session !== activeSession()) return;
  nudge.inFlight = { dx: 0, dy: 0 };
  nudge.busy = false;
  showNudgePreview(nudge);
  void flushNudge(session, nudge);
}

/**
 * Arrow keys: 1 px, Shift = 10 px. Inside auto layout they reorder instead (Figma M12): along the
 * flow, the selection moves one place earlier or later. Returns false when the key isn't an arrow
 * or nothing is selected.
 */
let flowSteps: Promise<unknown> = Promise.resolve();

export function nudgeSelection(key: string, shift: boolean): boolean {
  const d = nudgeDelta(key, shift, useApp.getState().nudge);
  const ids = selectedIds();
  if (!d || !ids.length) return false;
  if (heldByInstance(ids) || heldBySuggestion(useEditor.getState().selection)) return true;
  const doc = docSnapshot().doc;
  const flow = doc ? flowDrag(doc, ids) : null;
  if (doc && flow) {
    const step = Math.sign(flow.axis === "x" ? d.dx : d.dy);
    // One reorder at a time, each read from the document the previous one left: a quick ↓ ↑
    // otherwise computes ↑ from the stale order and lands in the wrong place.
    if (step) flowSteps = flowSteps.then(() => {
      const now = docSnapshot().doc;
      const sel = selectedIds();
      const f = now && sel.length ? flowDrag(now, sel) : null;
      const cmd = now && f ? flowStepCommand(now, f, sel, step) : null;
      return cmd ? run(cmd) : undefined;
    }).catch(() => undefined);
    return true;
  }
  const session = activeSession();
  if (!session) return false;
  const nudge = nudges.get(session) ?? newNudge();
  nudges.set(session, nudge);
  const same = sameItems(ids, nudge.ids);
  if (nudge.busy && !same) return true; // finish the current run first
  const now = performance.now();
  if (!same || now - nudge.lastKey > NUDGE_BURST_MS || !nudge.burst) nudge.burst = `nudge:${ids.join(",")}:${Math.round(now)}`;
  nudge.lastKey = now;
  nudge.ids = ids;
  nudge.queued = { dx: nudge.queued.dx + d.dx, dy: nudge.queued.dy + d.dy };
  showNudgePreview(nudge);
  void flushNudge(session, nudge);
  return true;
}

/* ---------- Layers, pages, screens ---------- */

export const renameNode = (id: NodeId, name: string) => void run({ command: "node.rename", args: { id, name } });
export const setVisible = (ids: NodeId[], value: boolean) => void run({ command: "node.setVisible", args: { ids, value } });
export const setLocked = (ids: NodeId[], value: boolean) => void run({ command: "node.setLocked", args: { ids, value } });

/** ⇧⌘H: hide the selection, or show it when every selected layer is hidden (Figma). */
export function toggleVisibleSelection(): void {
  const doc = docSnapshot().doc;
  const ids = selectedIds();
  if (!doc || !ids.length) return;
  setVisible(ids, ids.every((id) => !doc.get(id)?.visible));
}

/** ⇧⌘L: lock the selection, or unlock it when every selected layer is locked. */
export function toggleLockedSelection(): void {
  const doc = docSnapshot().doc;
  const ids = selectedIds();
  if (!doc || !ids.length) return;
  setLocked(ids, !ids.every((id) => doc.get(id)?.locked));
}

export function setDevice(id: NodeId, device: DeviceType, presetId?: string): void {
  void run({ command: "screen.setDevice", args: { id, device, presetId: presetId ?? null } });
}

export async function duplicateAsDevice(id: NodeId, device: ScreenDeviceType, name: string): Promise<void> {
  const r = await run({ command: "screen.duplicateAsDevice", args: { id, device } }, { select: true });
  if (r) toast({ tone: "success", title: `Duplicated “${name}” as ${device[0]!.toUpperCase()}${device.slice(1)}` });
}

export async function createPage(): Promise<void> {
  const r = await run({ command: "page.create", args: {} });
  const id = r?.select?.[0];
  if (id) useEditor.getState().setPage(id);
}

export const renamePage = (id: NodeId, name: string) => void run({ command: "page.rename", args: { id, name } });

export async function deletePage(id: NodeId): Promise<void> {
  const doc = docSnapshot().doc;
  const pages = doc?.pages() ?? [];
  if (pages.length <= 1) {
    toast({ title: "A file needs at least one page" });
    return;
  }
  const r = await run({ command: "page.delete", args: { id } });
  if (r && useEditor.getState().pageId === id) useEditor.getState().setPage(docSnapshot().doc?.pages()[0] ?? null);
}

/** Copy a page (and everything on it) right after it, and open the copy. */
export async function duplicatePage(id: NodeId): Promise<void> {
  const r = await run({ command: "page.duplicate", args: { id } });
  const copy = r?.select?.[0];
  if (copy) useEditor.getState().setPage(copy);
}

/** Move a page up (-1) or down (+1) in the page list. */
export function movePage(id: NodeId, by: -1 | 1): void {
  const pages = docSnapshot().doc?.pages() ?? [];
  const i = pages.indexOf(id);
  const to = i + by;
  if (i < 0 || to < 0 || to >= pages.length) return;
  void run({ command: "page.reorder", args: { id, position: to } });
}

/* ---------- Panel bindings ---------- */

/** Preview an override on each of `ids` (computed from the node's committed state). */
export function previewNodes(ids: readonly NodeId[], make: (n: Node) => NodeOverride): void {
  const doc = docSnapshot().doc;
  if (!doc) return;
  const patch: Record<NodeId, NodeOverride> = {};
  for (const id of ids) {
    const n = doc.get(id);
    if (n) patch[id] = make(n);
  }
  usePreview.getState().set(patch);
}

/**
 * Wire a NumberInput to a command: scrubbing previews locally, releasing (or typing) commits one
 * command, and the preview stays until the server has applied it so the value never jumps back.
 */
export function numberBinding(
  ids: readonly NodeId[],
  make: (n: Node, v: number) => NodeOverride,
  toCommand: (v: number) => Command | null,
  /**
   * Per-layer edits of a Mixed value (Figma: ↑/↓, scrub, `Mixed+100` change each layer from its
   * own value): how to read a layer's value, and the command for some layers at one value.
   */
  each?: { read: (n: Node) => number; command: (ids: NodeId[], v: number) => Command | null },
) {
  const mapped = (f: (v: number) => number) => {
    const doc = docSnapshot().doc;
    const out = new Map<NodeId, number>();
    for (const id of ids) {
      const n = doc?.get(id);
      if (n) out.set(id, f(each!.read(n)));
    }
    return out;
  };
  return {
    onPreview: (v: number | null) => (v === null ? usePreview.getState().clear(ids) : previewNodes(ids, (n) => make(n, v))),
    onChange: (v: number) => {
      previewNodes(ids, (n) => make(n, v));
      void run(toCommand(v), { clear: ids });
    },
    ...(each
      ? {
          onPreviewEach: (f: ((v: number) => number) | null) => {
            if (!f) return usePreview.getState().clear(ids);
            const values = mapped(f);
            previewNodes([...values.keys()], (n) => make(n, values.get(n.id)!));
          },
          onChangeEach: (f: (v: number) => number) => void changeEach(mapped(f), make, each.command),
        }
      : {}),
  };
}

/** Run commands in order as one undo step, stopping at the first failure. */
export async function runAsOneStep(commands: readonly (Command | null)[], clear: readonly NodeId[] = []): Promise<ExecResult[]> {
  const { group, finish } = acquireUndoGroup("step");
  const results: ExecResult[] = [];
  try {
    for (const c of commands) {
      if (!c) continue;
      const r = await run(c, { undoGroup: group });
      if (!r) break;
      results.push(r);
    }
    return results;
  } finally {
    finish();
    if (clear.length) usePreview.getState().clear(clear);
  }
}

/** Commit per-layer values with one command per distinct value, all in one undo step. */
async function changeEach(values: Map<NodeId, number>, make: (n: Node, v: number) => NodeOverride, command: (ids: NodeId[], v: number) => Command | null): Promise<void> {
  const ids = [...values.keys()];
  previewNodes(ids, (n) => make(n, values.get(n.id)!));
  const byValue = new Map<number, NodeId[]>();
  for (const [id, v] of values) {
    const bucket = byValue.get(v);
    if (bucket) bucket.push(id);
    else byValue.set(v, [id]);
  }
  const { group, finish } = acquireUndoGroup("mixed");
  try {
    for (const [v, some] of byValue) if (!(await run(command(some, v), { undoGroup: group }))) break;
  } finally {
    finish();
    usePreview.getState().clear(ids);
  }
}
