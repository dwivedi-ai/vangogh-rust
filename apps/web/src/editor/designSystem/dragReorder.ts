import { useRef, useState, type DragEvent } from "react";

/*
 * Drag to reorder a list (mode columns, variable rows, component properties): the item follows the
 * pointer as the browser's drag image, a 2 px line shows where it lands, Esc cancels (the browser
 * ends the drag), and only a real move commits. Items mark themselves with `data-reorder-item`;
 * the line goes before the item the pointer is over the first half of (after the last one past
 * them all). Pure parts are exported for tests.
 */

/** Where a pointer at `pos` drops among items whose [start, end] spans are `spans`: 0…n (n = after the last). */
export function dropSlot(spans: readonly (readonly [number, number])[], pos: number): number {
  const i = spans.findIndex(([a, b]) => pos < (a + b) / 2);
  return i < 0 ? spans.length : i;
}

/** `list` with the items at `picked` (indices) moved together to slot `slot`, keeping their order. */
export function moveToSlot<T>(list: readonly T[], picked: readonly number[], slot: number): T[] {
  const set = new Set(picked);
  const moving = list.filter((_, i) => set.has(i));
  const before = list.slice(0, slot).filter((_, i) => !set.has(i));
  const after = list.slice(slot).filter((_, i) => !set.has(i + slot));
  return [...before, ...moving, ...after];
}

/** Whether dropping the items at `picked` into `slot` changes nothing (the line isn't shown). */
export function isNoMove(picked: readonly number[], slot: number): boolean {
  const s = [...picked].sort((a, b) => a - b);
  const contiguous = s.every((v, i) => i === 0 || v === s[i - 1]! + 1);
  return contiguous && slot >= s[0]! && slot <= s[s.length - 1]! + 1;
}

export interface DragReorder {
  /** The index being dragged (null when not dragging). */
  from: number | null;
  /** The indices moving with it (it included). */
  moving: readonly number[];
  /** On the list's container. */
  container: {
    onDragOver: (e: DragEvent) => void;
    onDrop: (e: DragEvent) => void;
    onDragLeave: (e: DragEvent) => void;
  };
  /** On the element the user grabs (a row, a header or a grip) for item `index`. */
  handle: (index: number) => {
    draggable: true;
    onDragStart: (e: DragEvent) => void;
    onDragEnd: () => void;
  };
  /** `data-drop` for item `index`: "before" | "after" | undefined. */
  dropAt: (index: number) => "before" | "after" | undefined;
}

/**
 * `axis` "y" for rows, "x" for columns. `picked(from)` lists the indices that move with the
 * dragged one (a multi-selection), default just it. `clamp(moving, slot)` keeps a drop where it is
 * allowed (the line shows the clamped place). `onMove(picked, slot)` commits.
 */
export function useDragReorder({ axis, count, picked, clamp, onMove }: { axis: "x" | "y"; count: number; picked?: (from: number) => number[]; clamp?: (moving: readonly number[], slot: number) => number; onMove: (picked: number[], slot: number) => void }): DragReorder {
  const [state, setState] = useState<{ from: number; moving: number[]; slot: number | null } | null>(null);
  const container = useRef<HTMLElement | null>(null);

  const slotOf = (e: DragEvent) => {
    const root = (container.current ??= e.currentTarget as HTMLElement);
    const items = [...root.querySelectorAll<HTMLElement>("[data-reorder-item]")];
    const spans = items.map((el) => {
      const r = el.getBoundingClientRect();
      return axis === "y" ? ([r.top, r.bottom] as const) : ([r.left, r.right] as const);
    });
    const slot = dropSlot(spans, axis === "y" ? e.clientY : e.clientX);
    return clamp && state ? clamp(state.moving, slot) : slot;
  };

  return {
    from: state?.from ?? null,
    moving: state?.moving ?? [],
    container: {
      onDragOver: (e) => {
        if (!state) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "move";
        container.current = e.currentTarget as HTMLElement;
        const slot = slotOf(e);
        if (slot !== state.slot) setState({ ...state, slot });
      },
      onDrop: (e) => {
        if (!state) return;
        e.preventDefault();
        const slot = slotOf(e);
        setState(null);
        if (!isNoMove(state.moving, slot)) onMove(state.moving, slot);
      },
      onDragLeave: (e) => {
        if (state && !(e.currentTarget as HTMLElement).contains(e.relatedTarget as globalThis.Node | null)) setState({ ...state, slot: null });
      },
    },
    handle: (index) => ({
      draggable: true,
      onDragStart: (e) => {
        e.stopPropagation();
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", String(index));
        const item = (e.currentTarget as HTMLElement).closest<HTMLElement>("[data-reorder-item]");
        if (item && item !== e.currentTarget) e.dataTransfer.setDragImage(item, 12, item.offsetHeight / 2);
        setState({ from: index, moving: picked?.(index) ?? [index], slot: null });
      },
      onDragEnd: () => setState(null),
    }),
    dropAt: (index) => {
      if (!state || state.slot === null || isNoMove(state.moving, state.slot)) return undefined;
      if (state.slot === index) return "before";
      if (state.slot === count && index === count - 1) return "after";
      return undefined;
    },
  };
}
