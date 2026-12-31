import type { NodeId } from "@vangogh/engine";
import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { exec, heldBySuggestion } from "../doc/actions";
import { dropTarget, pageDropPosition, zoneAt, type DropZone, type LayerDrop } from "../doc/layerDrop";
import { topLevelIds } from "../doc/selection";
import { docSnapshot } from "../doc/useFileSync";
import { placementDoc } from "../doc/scene";
import { useEditor } from "../store";

type List = RefObject<HTMLDivElement | null>;
interface RowDrag<T> {
  canStart?: (e: ReactPointerEvent) => boolean;
  /** Checked once, when the press becomes a drag: true ends it there. */
  refuse?: (id: NodeId) => boolean;
  move: (list: List, id: NodeId, e: PointerEvent, previous: T | null) => T | null;
  commit: (drag: T) => void;
}

/** Both page and layer rows stay clicks until dragged four pixels. One drop commits one command. */
function useRowDrag<T>(list: List, behavior: RowDrag<T>) {
  const [drag, setDrag] = useState<T | null>(null);
  const suppressClick = useRef(false);
  const cancel = useRef<(() => void) | null>(null);
  useEffect(() => () => cancel.current?.(), []);
  const onPress = useCallback((id: NodeId, e: ReactPointerEvent) => {
    if (e.button !== 0 || (behavior.canStart && !behavior.canStart(e))) return;
    cancel.current?.();
    const start = { x: e.clientX, y: e.clientY };
    let current: T | null = null;
    let checked = false;
    const listeners = new AbortController();
    const { signal } = listeners;
    const finish = () => {
      listeners.abort();
      cancel.current = null;
      document.body.style.removeProperty("cursor");
      setDrag(null);
    };
    cancel.current = finish;
    window.addEventListener("pointermove", (ev) => {
      if (!current && Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < 4) return;
      if (!checked) {
        checked = true;
        if (behavior.refuse?.(id)) return finish();
      }
      const next = behavior.move(list, id, ev, current);
      if (!next) return;
      if (!current) document.body.style.cursor = "grabbing";
      current = next;
      setDrag(current);
    }, { signal });
    window.addEventListener("pointerup", () => {
      finish();
      if (!current) return;
      suppressClick.current = true;
      setTimeout(() => (suppressClick.current = false), 0);
      behavior.commit(current);
    }, { signal });
    window.addEventListener("pointercancel", finish, { signal });
    window.addEventListener("keydown", (ev) => {
      if (ev.key !== "Escape" || !current) return;
      ev.preventDefault();
      ev.stopPropagation();
      finish();
    }, { capture: true, signal });
  }, [list, behavior]);
  return { drag, onPress, suppressClick };
}

interface LayerDrag {
  ids: NodeId[];
  hint: { rowId: NodeId; zone: DropZone } | null;
  drop: LayerDrop | null;
}

const layers: RowDrag<LayerDrag> = {
  canStart: (e) => !(e.target as Element).closest("button, input"),
  // Moving a layer the suggestion in view holds waits for it to be accepted.
  refuse: (id) => {
    const { selection } = useEditor.getState();
    return heldBySuggestion(selection.includes(id) ? selection : [id]);
  },
  move(tree, id, ev, previous) {
    const doc = docSnapshot().doc;
    if (!doc) return null;
    const st = useEditor.getState();
    const selected = st.selection.includes(id);
    const ids = previous?.ids ?? (selected ? topLevelIds(doc, st.selection) : [id]);
    if (!previous && !selected) st.select([id]);
    const row = document.elementFromPoint(ev.clientX, ev.clientY)?.closest<HTMLElement>("[role=treeitem]");
    const next: LayerDrag = { ids, hint: null, drop: null };
    if (row && tree.current?.contains(row) && row.dataset.id) {
      const r = row.getBoundingClientRect();
      const zone = zoneAt(doc, row.dataset.id, ev.clientY - r.top, r.height);
      next.drop = dropTarget(doc, ids, row.dataset.id, zone, useEditor.getState().expanded);
      // Nothing goes into a layer the canvas draws where the document doesn't have it.
      if (next.drop && !placementDoc()?.get(next.drop.parent)) next.drop = null;
      if (next.drop) next.hint = { rowId: row.dataset.id, zone };
    }
    const viewport = tree.current?.closest<HTMLElement>(".bui-scroll__viewport");
    if (viewport) {
      const v = viewport.getBoundingClientRect();
      if (ev.clientY < v.top + 24) viewport.scrollTop -= 12;
      else if (ev.clientY > v.bottom - 24) viewport.scrollTop += 12;
    }
    return next;
  },
  commit({ ids, drop }) {
    if (drop) void exec("node.move", { ids, parent: drop.parent, position: drop.position });
  },
};

const pages: RowDrag<{ id: NodeId; slot: number | null }> = {
  move(list, id, ev) {
    const bounds = list.current?.getBoundingClientRect();
    if (bounds && (ev.clientX < bounds.left - 40 || ev.clientX > bounds.right + 40)) return { id, slot: null };
    const rows = [...(list.current?.querySelectorAll<HTMLElement>(".page-row[data-id]") ?? [])];
    const index = rows.findIndex((row) => {
      const r = row.getBoundingClientRect();
      return ev.clientY < r.top + r.height / 2;
    });
    return { id, slot: index < 0 ? rows.length : index };
  },
  commit({ id, slot }) {
    if (slot === null) return;
    const position = pageDropPosition(docSnapshot().doc?.pages() ?? [], id, slot);
    if (position !== null) void exec("page.reorder", { id, position });
  },
};

export const useLayerDrag = (tree: List) => useRowDrag(tree, layers);
export const usePageDrag = (list: List) => useRowDrag(list, pages);
