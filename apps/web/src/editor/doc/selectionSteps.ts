import type { NodeId } from "@vangogh/engine";
import { useEditor } from "../store";
import { undoGroupOpen } from "./undoGroups";
import { activeSession } from "./useFileSync";
import type { FileSession } from "./session";

/*
 * Selection changes are undo steps, as in Figma (UF2.24, decision D21): a change the person makes
 * (a click, a marquee, ⌘A, Tab, a Layers row) goes to the server as a `select {before, selection}`
 * step, so ⌘Z gives the previous selection back and ⇧⌘Z re-applies it. Selections the app sets
 * itself — what a command selects, an undo's restored selection, a page switch, layers that
 * disappeared — are not steps: they run inside `asSystem`.
 *
 * Changes made while a pointer is down (a marquee growing, a click before a drag) are one step,
 * sent when the pointer goes up, or before the next command/undo/redo (`flushSelection`): the
 * server takes a selection step into the edit right after it, so the order on the wire matters.
 */

/** Largest selections recorded (as with the selection kept on each command's step). */
const MAX_RECORDED = 2000;

let systemDepth = 0;
/** A pointer can go up after navigation. A different file may reuse the same layer IDs. */
const pending = new WeakMap<FileSession, readonly NodeId[]>();
let pointerDown = false;
let installed = false;

/** Run `fn`, whose selection changes are the app's own (not undo steps). */
export function asSystem<T>(fn: () => T): T {
  systemDepth++;
  try {
    return fn();
  } finally {
    systemDepth--;
  }
}

const same = (a: readonly NodeId[], b: readonly NodeId[]) => a.length === b.length && a.every((id, i) => id === b[i]);

/** Send the pending selection step now (before a command, an undo or a redo, and on pointer up). */
export function flushSelection(): void {
  const session = activeSession();
  if (!session) return;
  const before = pending.get(session);
  if (!before) return;
  pending.delete(session);
  const now = useEditor.getState().selection;
  if (same(before, now) || before.length > MAX_RECORDED || now.length > MAX_RECORDED) return;
  session.select(before, now).catch(() => {
    // A failed selection step only loses that ⌘Z stop; the selection itself is local.
  });
}

/** Start recording (once per app; the editor's store outlives files). */
export function installSelectionSteps(): void {
  if (installed) return;
  installed = true;
  useEditor.subscribe((s, prev) => {
    if (s.selection === prev.selection) return;
    // Switching page or file clears the selection: not a step. Inside a gesture's undo group (a new
    // text being typed) the selection belongs to the gesture: a step there would end the group.
    const session = activeSession();
    if (systemDepth > 0 || s.pageId !== prev.pageId || !session || undoGroupOpen()) {
      // A system change while a person's change waits: keep the person's `before`, so the step
      // still runs from what the person last chose; drop it if it ends where it began.
      return;
    }
    if (!pending.has(session)) pending.set(session, prev.selection);
    if (!pointerDown) queueMicrotask(() => !pointerDown && flushSelection());
  });
  window.addEventListener("pointerdown", () => (pointerDown = true), true);
  const up = () => {
    pointerDown = false;
    // After the gesture's own handlers (a drag's command flushes first, in `run`).
    queueMicrotask(flushSelection);
  };
  window.addEventListener("pointerup", up, true);
  window.addEventListener("pointercancel", up, true);
  window.addEventListener("blur", up);
}
