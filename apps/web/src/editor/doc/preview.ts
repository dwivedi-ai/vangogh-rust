import type { DocMirror, NodeId } from "@vangogh/engine";
import { create } from "zustand";
import type { NodeOverride, Overrides } from "./geometry";
import type { Guide, Spacing } from "./snapping";

/**
 * Local, uncommitted changes drawn over the synced document while a gesture is in progress
 * (dragging, resizing, scrubbing a number). The gesture commits one command on release; the
 * override is cleared once the server has applied it, so the canvas never flickers back.
 */
/**
 * Live auto layout for previews (installed by `relayout.ts` once its module loads): the layout
 * overrides that the explicit overrides (and an optional reorder) imply — what the server's
 * layout pass will store. `pinned` layers keep their explicit transform (the one being dragged).
 */
type RelayoutFn = (explicit: Overrides, order: Reorder | null) => Overrides;
/** A preview reorder inside an auto-layout frame: its children in their new flow order. */
export interface Reorder {
  parent: NodeId;
  ids: readonly NodeId[];
}

let relayout: RelayoutFn | null = null;
export function setRelayout(fn: RelayoutFn | null) {
  relayout = fn;
}

function merge(explicit: Overrides, order: Reorder | null, pinned: ReadonlySet<NodeId>): { overrides: Overrides; layout: Overrides } {
  if (!relayout || (!Object.keys(explicit).length && !order)) return { overrides: explicit, layout: NO_OVERRIDES };
  let layout: Overrides;
  try {
    layout = relayout(explicit, order);
  } catch (e) {
    console.warn("[vangogh] live re-layout failed:", e);
    return { overrides: explicit, layout: NO_OVERRIDES };
  }
  const ids = Object.keys(layout);
  if (!ids.length) return { overrides: explicit, layout };
  const out: Record<NodeId, NodeOverride | undefined> = { ...explicit };
  for (const id of ids) {
    const l = layout[id]!;
    out[id] = pinned.has(id) ? { ...l, ...explicit[id] } : { ...explicit[id], ...l };
  }
  return { overrides: out, layout };
}

const NO_OVERRIDES: Overrides = {};
const NO_PINNED: ReadonlySet<NodeId> = new Set();

interface PreviewState {
  /** What the canvas draws: the explicit overrides plus the live re-layout they imply. */
  overrides: Overrides;
  /** The gesture's own changes. */
  explicit: Overrides;
  /** The re-layout part of `overrides` (e.g. the slot a dragged item will land in). */
  layout: Overrides;
  order: Reorder | null;
  pinned: ReadonlySet<NodeId>;
  /** Where a dragged item will land in its auto layout (page space), drawn as a placeholder. */
  slot: { x: number; y: number; w: number; h: number } | null;
  /** Smart guides shown while moving (page space). */
  guides: readonly Guide[];
  /** Equal-spacing markers shown while moving (page space). */
  spacings: readonly Spacing[];
  /** Frame a drag would drop the selection into (when it differs from the current parent). */
  dropTarget: NodeId | null;
  /** Where layers dropped into an auto-layout frame go: the blue line between its layers (page space). */
  insertion: { x1: number; y1: number; x2: number; y2: number } | null;
  /** A whole-document preview for drags that change the tree (reparenting, Alt-duplicate). */
  doc: DocMirror | null;
  set: (patch: Record<NodeId, NodeOverride | undefined>, opts?: { order?: Reorder | null; pinned?: readonly NodeId[]; slot?: PreviewState["slot"] }) => void;
  clear: (ids?: readonly NodeId[]) => void;
  setDrag: (drag: { guides: readonly Guide[]; spacings?: readonly Spacing[]; dropTarget: NodeId | null; doc: DocMirror | null; insertion?: PreviewState["insertion"] }) => void;
  endDrag: () => void;
}

const NO_GUIDES: readonly Guide[] = [];
const NO_SPACINGS: readonly Spacing[] = [];

export const usePreview = create<PreviewState>()((set) => ({
  overrides: {},
  explicit: {},
  layout: NO_OVERRIDES,
  order: null,
  pinned: NO_PINNED,
  slot: null,
  guides: NO_GUIDES,
  spacings: NO_SPACINGS,
  dropTarget: null,
  insertion: null,
  doc: null,
  setDrag: ({ guides, spacings = NO_SPACINGS, dropTarget, doc, insertion = null }) =>
    set((s) => ({
      guides: guides.length === 0 && s.guides.length === 0 ? s.guides : guides,
      spacings: spacings.length === 0 && s.spacings.length === 0 ? s.spacings : spacings,
      dropTarget,
      doc,
      insertion,
    })),
  endDrag: () =>
    set((s) =>
      s.guides.length || s.spacings.length || s.dropTarget || s.doc || s.slot || s.insertion
        ? { guides: NO_GUIDES, spacings: NO_SPACINGS, dropTarget: null, doc: null, slot: null, insertion: null }
        : s,
    ),
  set: (patch, opts) =>
    set((s) => {
      const explicit = { ...s.explicit, ...patch };
      for (const [id, v] of Object.entries(patch)) if (v === undefined) delete explicit[id];
      const order = opts && "order" in opts ? (opts.order ?? null) : s.order;
      const pinned = opts?.pinned ? new Set(opts.pinned) : s.pinned;
      return { explicit, order, pinned, ...merge(explicit, order, pinned), ...(opts && "slot" in opts ? { slot: opts.slot ?? null } : {}) };
    }),
  clear: (ids) =>
    set((s) => {
      if (!ids)
        return Object.keys(s.overrides).length || s.doc || s.guides.length || s.spacings.length || s.order
          ? { overrides: {}, explicit: {}, layout: NO_OVERRIDES, order: null, pinned: NO_PINNED, slot: null, guides: NO_GUIDES, spacings: NO_SPACINGS, dropTarget: null, insertion: null, doc: null }
          : s;
      if (!ids.some((id) => id in s.explicit) && !(s.order && ids.some((id) => s.order!.ids.includes(id)))) return s;
      const explicit = { ...s.explicit };
      for (const id of ids) delete explicit[id];
      const order = s.order && ids.some((id) => s.order!.ids.includes(id)) ? null : s.order;
      const pinned = s.pinned.size ? new Set([...s.pinned].filter((id) => !ids.includes(id))) : s.pinned;
      return { explicit, order, pinned, ...merge(explicit, order, pinned), slot: order ? s.slot : null };
    }),
}));

