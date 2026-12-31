import type { Affine, DocMirror, Node, NodeId, Rect } from "@vangogh/engine";
import { frameLike } from "../doc/kinds";
import { beginUndoGroup, endUndoGroup, heldBySuggestion, rememberDuplicate, run } from "../doc/actions";
import { boxTransform, resizeCommand, resizeRect, translateCommand, type Handle, type ResizeBox, type ResizeModifiers } from "../doc/commands";
import { parentDelta, rotatedTransform, rotationDegrees, selectionBounds, translated, vectorToLocal, worldBounds, worldCenter, worldTransform, type Point } from "../doc/geometry";
import { duplicateOps, previewDoc, reparentOps } from "../doc/movePreview";
import { usePreview } from "../doc/preview";
import { containerAt, sectionHome, topLevelIds } from "../doc/selection";
import { pixelSnap } from "../viewState";
import { SNAP_SCREEN_PX, resizeGuides, snapMove, snapResize, snapTargets } from "../doc/snapping";
import { groupResize, type GeometryItem } from "../doc/groupTransform";
import { lineGeometry, snapAngle } from "../doc/lines";
import { constraintOverrides } from "../doc/layout";
import { IDENTITY, apply, invert } from "@vangogh/engine";
import { placementDoc, shownDoc } from "../doc/scene";
import { flowDrag, flowOf, flowOrder, insertPosition, insertionIndex, insertionLine, movePosition } from "../doc/reorder";
import { scaleFactor, scaleOrigin, scaleOverrides } from "../doc/scale";

/*
 * Drag gestures shared by the canvas and the screen headers. While the pointer moves they only
 * update the local preview; `commit()` sends exactly one command and the preview is dropped once
 * the server has applied it.
 */

interface MoveModifiers {
  /** Shift: constrain to the dominant axis. */
  constrain: boolean;
  /** Alt: leave a copy behind (Alt-drag duplicate). */
  duplicate: boolean;
  /** Pointer in page space (decides the frame the selection is dropped into). */
  pointer: Point | null;
  /** Current zoom (the snap threshold is in screen pixels). */
  zoom: number;
  /**
   * ⌃ held on macOS, S on Windows/Linux: snapping suspended (Figma M6), and a drop into an
   * auto-layout frame lands where it is, with Ignore auto layout on (C9).
   */
  noSnap?: boolean;
  /** Space held after the drag started: no nesting, the layers stay in their parent (Figma M14). */
  noNest?: boolean;
}

export interface MoveGesture {
  readonly ids: NodeId[];
  /** Page-space pointer offset since the press. */
  update(dx: number, dy: number, mods: MoveModifiers): void;
  commit(): void;
  cancel(): void;
}

/**
 * Move the selection: smart guides + pixel snapping, dropping into the frame under the pointer
 * (not for screens), Alt to duplicate. Children of an auto-layout frame are reordered while the
 * pointer stays over it (P4.4). Exactly one command on release.
 */
export function beginMove(ids: readonly NodeId[], pageId: NodeId | null = null): MoveGesture | null {
  // Gestures read what is drawn; what they move is never a layer the suggestion in view holds.
  const doc = shownDoc();
  const place = placementDoc();
  if (!doc || !place || heldBySuggestion(ids)) return null;
  const top = topLevelIds(doc, ids.filter((id) => doc.get(id) && !doc.get(id)!.locked));
  const bounds = selectionBounds(doc, top);
  if (!top.length || !bounds) return null;
  const base = new Map<NodeId, Affine>(top.map((id) => [id, doc.get(id)!.transform]));
  const targets = snapTargets(doc, top);
  // Whole pixels when nothing snaps: the View setting, and always for frames and sections (Figma, UF1.14).
  const pixel = pixelSnap() || top.some((id) => frameLike(doc.get(id)!) || doc.get(id)!.kind === "section");
  // Sections only go on pages and in sections.
  const sections = top.some((id) => doc.get(id)!.kind === "section");
  // Screens stay on their page; other layers can be dropped into frames.
  const canReparent = !!pageId && !top.some((id) => doc.isScreen(id));
  const exclude = new Set(top);
  const flow = flowDrag(doc, top);
  // Figma's nesting rule: only into frames the selection is smaller than (its own parent excepted).
  const parents = new Set(top.map((id) => doc.get(id)!.parent));
  const fit = { w: bounds.w, h: bounds.h, keep: parents.size === 1 ? [...parents][0]! : null };
  const flowBox = flow ? worldBounds(doc, flow.parent) : null;
  let last = { dx: 0, dy: 0, parent: null as NodeId | null, duplicate: false, position: null as number | null, absolute: false };
  let reordering = false;
  // While reordering, the dragged layers are drawn lifted onto the page, on top of everything
  // (Figma), from a preview document built once; the live document keeps them in the frame for
  // the layout pass.
  let lifted: ReturnType<typeof previewDoc> | null = null;
  const preview = usePreview.getState();
  const follow = (dx: number, dy: number) => {
    const patch: Record<NodeId, { transform: Affine }> = {};
    for (const [id, t] of base) {
      const d = parentDelta(doc, id, dx, dy);
      patch[id] = { transform: translated(t, d.x, d.y) };
    }
    return patch;
  };
  return {
    ids: top,
    update(dx, dy, mods) {
      if (mods.constrain) {
        if (Math.abs(dx) >= Math.abs(dy)) dy = 0;
        else dx = 0;
      }
      const p = mods.pointer;
      if (flow && flowBox && p && !mods.duplicate && !mods.noNest && !mods.noSnap && p.x >= flowBox.x && p.x <= flowBox.x + flowBox.w && p.y >= flowBox.y && p.y <= flowBox.y + flowBox.h) {
        // Reorder: the layers follow the pointer (pinned), the frame lays the rest out around the
        // place they'd take, drawn as the slot.
        const order = flowOrder(doc, flow, top, insertionIndex(doc, flow, top, p));
        reordering = true;
        last = { dx, dy, parent: null, duplicate: false, position: movePosition(doc, flow, top, order), absolute: false };
        if (!lifted && pageId) lifted = previewDoc(doc, reparentOps(doc, top, pageId, 0, 0));
        const patch = lifted ? Object.fromEntries(top.map((id) => [id, { transform: translated(worldTransform(doc, id), dx, dy) }])) : follow(dx, dy);
        preview.set(patch, { order: { parent: flow.parent, ids: order }, pinned: top });
        const placed = usePreview.getState().layout;
        usePreview.setState({ slot: placed[top[0]!] ? worldBounds(doc, top[0]!, placed) : null });
        preview.setDrag({ guides: [], dropTarget: null, doc: lifted });
        return;
      }
      if (reordering) {
        // Left the frame: back to a plain move (or a drop elsewhere).
        reordering = false;
        preview.set({}, { order: null, pinned: [], slot: null });
      }
      last.position = null;
      // Suspended snapping still lands on whole pixels (snapMove without targets).
      const snapped = mods.noSnap ? snapMove(bounds, dx, dy, [], 0, pixel) : snapMove(bounds, dx, dy, targets, SNAP_SCREEN_PX / mods.zoom, pixel);
      let parent: NodeId | null = null;
      let absolute = false;
      // ⌥-drag copies go into the frame under the pointer too (Figma, UF2.13).
      if (canReparent && mods.pointer && !mods.noNest) {
        const c = sectionHome(place, containerAt(place, pageId!, mods.pointer, undefined, exclude, fit), sections);
        if (top.some((id) => doc.get(id)!.parent !== c)) parent = c;
        // ⌃ / S over an auto-layout frame: in it, outside its flow, where dropped (Figma C9) —
        // also a re-drop of its own children.
        if (mods.noSnap && flowOf(doc, c)) {
          parent = c;
          absolute = true;
        }
      }
      // Into an auto-layout frame: at the place in its flow under the pointer, shown by a line (Figma).
      // The layout places them there, so nothing snaps.
      const into = parent && p && !absolute ? flowOf(doc, parent) : null;
      const index = into ? insertionIndex(doc, into, top, p!) : 0;
      const free = into ? { dx, dy, guides: [], spacings: [] } : snapped;
      last = { dx: free.dx, dy: free.dy, parent, duplicate: mods.duplicate, position: into ? insertPosition(doc, into, top, index) : null, absolute };
      if (parent || mods.duplicate) {
        // Tree-changing drags render from a preview document (correct clipping and stacking).
        // A copy dropped into another frame draws there (not clipped by the old parent): the copies
        // left behind, and the moving originals in the target.
        const ops = mods.duplicate
          ? parent
            ? [...duplicateOps(doc, top, 0, 0).filter((o) => o.op === "create"), ...reparentOps(doc, top, parent, last.dx, last.dy)]
            : duplicateOps(doc, top, last.dx, last.dy)
          : reparentOps(doc, top, parent!, last.dx, last.dy);
        preview.clear(top);
        const insertion = into ? insertionLine(doc, into, top, index) : null;
        preview.setDrag({ guides: free.guides, spacings: free.spacings, dropTarget: parent, doc: previewDoc(doc, ops), insertion });
        return;
      }
      preview.set(follow(last.dx, last.dy));
      preview.setDrag({ guides: snapped.guides, spacings: snapped.spacings, dropTarget: null, doc: null });
    },
    commit() {
      const { dx, dy, parent, duplicate, position, absolute } = last;
      if (reordering) {
        // Back into the flow at the new place, or where they were (auto layout places them).
        const cmd = position === null ? null : { command: "node.move", args: { ids: top, parent: flow!.parent, position } };
        // Unpinned, they drop into their slot now; the preview goes once the server has applied it.
        usePreview.getState().set({}, { pinned: [] });
        usePreview.getState().endDrag();
        void run(cmd, { clear: top });
        return;
      }
      if (duplicate && parent) {
        // A copy dropped into another frame: duplicate, then move the copies in (one undo step).
        const st = usePreview.getState();
        st.setDrag({ guides: [], dropTarget: null, doc: st.doc, insertion: null });
        void (async () => {
          const group = beginUndoGroup("duplicate");
          try {
            const r = await run({ command: "node.duplicate", args: { ids: top, dx, dy } }, { select: true, undoGroup: group });
            const copies = r?.select ?? [];
            if (!copies.length) return;
            const into = position !== null ? { command: "node.move", args: { ids: copies, parent, position } } : { command: "node.translate", args: { ids: copies, dx: 0, dy: 0, parent } };
            await run(into, { undoGroup: group, clear: top });
            rememberDuplicate(top, copies);
          } finally {
            endUndoGroup(group);
            usePreview.getState().endDrag();
          }
        })();
        return;
      }
      const cmd = duplicate
        ? dx === 0 && dy === 0
          ? null
          : { command: "node.duplicate", args: { ids: top, dx, dy } }
        : parent
          ? position !== null
            ? { command: "node.move", args: { ids: top, parent, position } }
            : { command: "node.translate", args: { ids: top, dx, dy, parent, ...(absolute ? { absolute: true } : {}) } }
          : translateCommand(top, dx, dy);
      // Guides go away on release; a tree-changing preview stays until the server applied it.
      const st = usePreview.getState();
      st.setDrag({ guides: [], dropTarget: null, doc: cmd ? st.doc : null, insertion: null });
      void run(cmd, { clear: top, select: duplicate })
        .then((r) => duplicate && r && rememberDuplicate(top, r.select))
        .finally(() => usePreview.getState().endDrag());
    },
    cancel() {
      preview.clear(top);
      preview.endDrag();
    },
  };
}

export interface ResizeGesture {
  readonly id: NodeId;
  /** Page-space pointer offset since the press; `zoom` sets the snap threshold. */
  update(dx: number, dy: number, mods: ResizeModifiers & { zoom: number }): void;
  commit(): void;
  cancel(): void;
}

/** True for transforms that keep a layer axis-aligned and unmirrored (its page bounds = its box). */
const axisAligned = (m: Affine) => Math.abs(m.b) < 1e-9 && Math.abs(m.c) < 1e-9 && m.a > 0 && m.d > 0;

/** Keep local child previews out of the command. The store resolves them
 * against current pins, including changes made during the drag. */
function previewResize(doc: DocMirror, items: readonly GeometryItem[], moved: readonly NodeId[], ignore: boolean) {
  const next: ReturnType<typeof constraintOverrides> = {};
  for (const { id, size, transform } of items) {
    const n = doc.get(id);
    if (n) constraintOverrides(doc, id, n.size, size, next, ignore);
    next[id] = { size, transform };
  }
  const preview = usePreview.getState();
  const stale = moved.filter((id) => !(id in next));
  if (stale.length) preview.clear(stale);
  preview.set(next);
  return Object.keys(next);
}

export function beginResize(id: NodeId, handle: Handle): ResizeGesture | null {
  if (heldBySuggestion([id])) return null;
  const doc = shownDoc();
  const node: Node | undefined = doc?.get(id);
  if (!doc || !node || node.locked) return null;
  const world = worldTransform(doc, id);
  // Edges snap to siblings and the parent frame while the layer is axis-aligned (Figma).
  const snaps = axisAligned(world);
  const targets = snaps ? snapTargets(doc, [id]) : [];
  const bounds: Rect = { x: world.e, y: world.f, w: node.size.w * world.a, h: node.size.h * world.d };
  let rect: ResizeBox = { x: 0, y: 0, w: node.size.w, h: node.size.h };
  let ignore = false;
  let moved = [id];
  const preview = usePreview.getState();
  return {
    id,
    update(dx, dy, mods) {
      const s = snaps && targets.length ? snapResize(bounds, handle, dx, dy, targets, SNAP_SCREEN_PX / mods.zoom) : { dx, dy };
      rect = resizeRect(handle, node.size, vectorToLocal(world, s.dx, s.dy), mods);
      ignore = !!mods.ignoreConstraints;
      const size = { w: rect.w, h: rect.h };
      moved = previewResize(doc, [{ id, size, transform: boxTransform(node.transform, rect) }], moved, ignore);
      const final = { x: world.e + rect.x * world.a, y: world.f + rect.y * world.d, w: rect.w * world.a, h: rect.h * world.d };
      preview.setDrag({ guides: snaps ? resizeGuides(bounds, final, handle, !!mods.alt, targets) : [], dropTarget: null, doc: null });
    },
    commit() {
      preview.endDrag();
      void run(resizeCommand(node, rect, ignore), { clear: moved });
    },
    cancel() {
      preview.clear(moved);
      preview.endDrag();
    },
  };
}

export interface RotateGesture {
  readonly id: NodeId;
  /** Pointer in page space; Shift snaps the resulting rotation to 15° steps. Returns the layer's rotation now. */
  update(pointer: Point, snap: boolean): number;
  commit(): void;
  cancel(): void;
}

/** Rotate one layer around its center by dragging near a corner (Figma's rotate zones). */
export function beginRotate(id: NodeId, start: Point): RotateGesture | null {
  if (heldBySuggestion([id])) return null;
  const doc = shownDoc();
  const node = doc?.get(id);
  if (!doc || !node || node.locked) return null;
  const c = worldCenter(doc, id);
  const startAngle = Math.atan2(start.y - c.y, start.x - c.x);
  const startRotation = rotationDegrees(node.transform);
  let delta = 0;
  return {
    id,
    update(p, snap) {
      // Screen angles grow clockwise (y down); rotation is counter-clockwise positive.
      let d = -((Math.atan2(p.y - c.y, p.x - c.x) - startAngle) * 180) / Math.PI;
      if (snap) d = Math.round((startRotation + d) / 15) * 15 - startRotation;
      delta = ((((d + 180) % 360) + 360) % 360) - 180;
      usePreview.getState().set({ [id]: { transform: rotatedTransform(doc, id, delta) } });
      const r = startRotation + delta;
      return r > 180 ? r - 360 : r <= -180 ? r + 360 : r;
    },
    commit() {
      const cmd = Math.abs(delta) < 1e-6 ? null : { command: "node.rotate", args: { ids: [id], degrees: delta } };
      void run(cmd, { clear: [id] });
    },
    cancel() {
      usePreview.getState().clear([id]);
    },
  };
}

/** Resize a multi-selection by its bounds' handles: one `node.setGeometry` on release. */
export function beginGroupResize(ids: readonly NodeId[], handle: Handle): ResizeGesture | null {
  const doc = shownDoc();
  if (!doc || heldBySuggestion(ids)) return null;
  const top = topLevelIds(doc, ids.filter((id) => doc.get(id) && !doc.get(id)!.locked));
  const from = selectionBounds(doc, top);
  if (top.length < 2 || !from) return null;
  const targets = snapTargets(doc, top);
  let items: GeometryItem[] = [];
  let ignore = false;
  let moved = top;
  const preview = usePreview.getState();
  return {
    id: top[0]!,
    update(dx, dy, mods) {
      ignore = !!mods.ignoreConstraints;
      const s = targets.length ? snapResize(from, handle, dx, dy, targets, SNAP_SCREEN_PX / mods.zoom) : { dx, dy };
      // Through the opposite edge the selection flips, like one layer (Figma's default preference).
      const r = resizeRect(handle, { w: from.w, h: from.h }, { x: s.dx, y: s.dy }, mods);
      const to = { x: from.x + r.x, y: from.y + r.y, w: r.w, h: r.h };
      items = groupResize(doc, top, from, to, { x: r.flipX, y: r.flipY });
      moved = previewResize(doc, items, moved, ignore);
      preview.setDrag({ guides: resizeGuides(from, to, handle, !!mods.alt, targets), dropTarget: null, doc: null });
    },
    commit() {
      preview.endDrag();
      const changed = items.filter((i) => {
        const n = doc.get(i.id)!;
        const [t, u] = [n.transform, i.transform];
        return n.size.w !== i.size.w || n.size.h !== i.size.h || t.a !== u.a || t.b !== u.b || t.c !== u.c || t.d !== u.d || t.e !== u.e || t.f !== u.f;
      });
      void run(changed.length ? { command: "node.setGeometry", args: { items: changed, ...(ignore ? { ignoreConstraints: true } : {}) } } : null, { clear: moved });
    },
    cancel() {
      preview.clear(moved);
      preview.endDrag();
    },
  };
}

/** Rotate a multi-selection around its center (one `node.rotate` with a pivot). */
export function beginGroupRotate(ids: readonly NodeId[], start: Point): RotateGesture | null {
  const doc = shownDoc();
  if (!doc || heldBySuggestion(ids)) return null;
  const top = topLevelIds(doc, ids.filter((id) => doc.get(id) && !doc.get(id)!.locked));
  const b = selectionBounds(doc, top);
  if (top.length < 2 || !b) return null;
  const c = { x: b.x + b.w / 2, y: b.y + b.h / 2 };
  const startAngle = Math.atan2(start.y - c.y, start.x - c.x);
  // The selection's angle: the rotation its layers share (Figma turns the selection box with them), else 0.
  const angles = top.map((id) => rotationDegrees(doc.get(id)!.transform));
  const base = angles.every((a) => Math.abs(a - angles[0]!) < 1e-6) ? angles[0]! : 0;
  let delta = 0;
  return {
    id: top[0]!,
    update(p, snap) {
      let d = -((Math.atan2(p.y - c.y, p.x - c.x) - startAngle) * 180) / Math.PI;
      // Shift steps the absolute angle (0, 15, 30 …), not the change.
      if (snap) d = Math.round((base + d) / 15) * 15 - base;
      delta = ((((d + 180) % 360) + 360) % 360) - 180;
      usePreview.getState().set(Object.fromEntries(top.map((id) => [id, { transform: rotatedTransform(doc, id, delta, c) }])));
      const r = base + delta;
      return r > 180 ? r - 360 : r <= -180 ? r + 360 : r;
    },
    commit() {
      const cmd = Math.abs(delta) < 1e-6 ? null : { command: "node.rotate", args: { ids: top, degrees: delta, pivot: c } };
      void run(cmd, { clear: top });
    },
    cancel() {
      usePreview.getState().clear(top);
    },
  };
}

/** Drag one end of a line (its other end stays put). Shift snaps the angle to 45° steps. */
export function beginLineEnd(id: NodeId, end: "start" | "end"): { update(p: Point, snap: boolean): void; commit(): void; cancel(): void } | null {
  if (heldBySuggestion([id])) return null;
  const doc = shownDoc();
  const n = doc?.get(id);
  if (!doc || !n || n.kind !== "line" || n.locked) return null;
  const parentInv = n.parent && doc.get(n.parent)?.kind !== "page" ? invert(worldTransform(doc, n.parent)) : IDENTITY;
  const toParent = (p: Point) => apply(parentInv ?? IDENTITY, p.x, p.y);
  // Ends in parent space.
  const a = apply(n.transform, 0, 0);
  const b = apply(n.transform, n.size.w, 0);
  const fixed = end === "start" ? b : a;
  let pts = { x1: a.x, y1: a.y, x2: b.x, y2: b.y };
  return {
    update(p, snap) {
      let q = toParent(p);
      if (snap) q = snapAngle(fixed, q);
      q = { x: Math.round(q.x), y: Math.round(q.y) };
      pts = end === "start" ? { x1: q.x, y1: q.y, x2: fixed.x, y2: fixed.y } : { x1: fixed.x, y1: fixed.y, x2: q.x, y2: q.y };
      const g = lineGeometry(pts.x1, pts.y1, pts.x2, pts.y2);
      usePreview.getState().set({ [id]: { transform: g.transform, size: { w: g.length, h: 0 } } });
    },
    commit() {
      void run({ command: "line.setPoints", args: { id, ...pts } }, { clear: [id] });
    },
    cancel() {
      usePreview.getState().clear([id]);
    },
  };
}

/**
 * Scale tool (K): a handle drag scales the selection and everything about it (strokes, radii,
 * effects, text) proportionally about the opposite handle, or the center with Alt — previewed
 * live, committed as one `node.scale`.
 */
export function beginScale(ids: readonly NodeId[], handle: Handle): ResizeGesture | null {
  const doc = shownDoc();
  if (!doc || heldBySuggestion(ids)) return null;
  const top = topLevelIds(doc, ids.filter((id) => doc.get(id) && !doc.get(id)!.locked));
  if (!top.length) return null;
  const preview = usePreview.getState();
  let k = 1;
  let origin: Point = { x: 0, y: 0 };
  let touched: NodeId[] = [];
  return {
    id: top[0]!,
    update(dx, dy, mods) {
      const so = scaleOrigin(doc, top, handle, !!mods.alt);
      if (!so) return;
      origin = so.origin;
      k = Math.round(scaleFactor(handle, so.bounds, dx, dy, !!mods.alt) * 10000) / 10000;
      const ov = scaleOverrides(doc, top, k, origin);
      touched = Object.keys(ov);
      preview.set(ov);
    },
    commit() {
      void run(k === 1 ? null : { command: "node.scale", args: { ids: top, factor: k, origin } }, { clear: touched });
    },
    cancel() {
      preview.clear(touched);
    },
  };
}
