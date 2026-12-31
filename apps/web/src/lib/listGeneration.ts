import { useRef } from "react";

/*
 * Rows of a list (paints, effects, selection colours) are keyed by index, so an open picker
 * follows its slot. When the list changes under it — a local edit or an AI run removes or
 * reorders entries — the slot may hold a different item, and the picker would edit that one
 * (H1 U19). A generation number that changes on such structural changes, put into the row keys,
 * remounts the rows and closes their pickers; a single in-place edit (typing in the picker,
 * dragging a gradient handle) keeps them open.
 */

/** Whether `next` is more than `prev` with at most one entry edited in place. */
export function structuralChange(prev: readonly unknown[], next: readonly unknown[]): boolean {
  if (prev.length !== next.length) return true;
  let changed = 0;
  for (let i = 0; i < next.length; i++) {
    if (prev[i] !== next[i] && JSON.stringify(prev[i]) !== JSON.stringify(next[i]) && ++changed > 1) return true;
  }
  return false;
}

/** A number that changes whenever `list` changes structurally (see `structuralChange`). */
export function useListGeneration(list: readonly unknown[]): number {
  const state = useRef({ list, gen: 0 });
  if (state.current.list !== list) {
    if (structuralChange(state.current.list, list)) state.current.gen++;
    state.current.list = list;
  }
  return state.current.gen;
}
