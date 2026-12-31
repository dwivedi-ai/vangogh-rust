import { setStepScope } from "@vangogh/ui";

/**
 * The gesture whose commands are one undo step (a new text layer: created on the Text tool's
 * click, then typed into, styled from the panels…). While it is open every command joins it.
 */
let openGroup: string | null = null;

/** Start an undo group; returns its key. */
export function beginUndoGroup(kind: string): string {
  openGroup = `${kind}:${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`;
  return openGroup;
}

/** Whether a gesture's undo group is open (its selection changes are part of it, not steps: UF2.24). */
export const undoGroupOpen = () => openGroup !== null;

/** Stop adding commands to `group` (if it is still the open one). */
export function endUndoGroup(group: string): void {
  if (openGroup === group) openGroup = null;
}

export const currentUndoGroup = () => openGroup ?? undefined;

/** Nested steps join the outer gesture, which retains ownership of its undo group. */
export function acquireUndoGroup(kind: string) {
  const own = !openGroup;
  const group = openGroup ?? beginUndoGroup(kind);
  return { group, finish: () => { if (own) endUndoGroup(group); } };
}

/** Run commands that depend on each other's results as a single step. */
export async function inOneStep<T>(step: (group: string) => Promise<T>): Promise<T> {
  const { group, finish } = acquireUndoGroup("step");
  try {
    return await step(group);
  } finally {
    finish();
  }
}

// A field's ↑/↓ presses are one undo step until it blurs or a value is typed (Figma; UF2.35): each
// press's commands carry the run's group (a gesture's open group, e.g. a new text's, takes them).
// The group is open only while the press's `onChange` runs: `run` reads it synchronously.
const PAGE_LOAD = Math.random().toString(36).slice(2, 8);
setStepScope((burst, step) => {
  if (openGroup) return step();
  const group = `field:${PAGE_LOAD}:${burst}`;
  openGroup = group;
  try {
    step();
  } finally {
    endUndoGroup(group);
  }
});
