import { boundsOf, type AutoLayout, type Constraint, type Constraints, type CrossAlign, type LayoutItem, type MainAlign, type Node, type NodeId, type Sizing } from "@vangogh/engine";
import { frameLike } from "./kinds";

/*
 * Auto layout, resizing and constraints in the editor (TODO P4.1, P4.4; docs/07). The rules
 * mirror the Rust side (`vangogh-commands/src/layout.rs`, `layout_markup.rs`, `vangogh-doc/src/layout.rs`):
 * keep them in step.
 */

type Lookup = { get(id: NodeId): Node | undefined };

const NO_ITEM: LayoutItem = { sizingH: "fixed", sizingV: "fixed", absolute: false };

/** Effective sizing per axis; text hugs through its resize mode (auto width hugs both axes). */
export function effectiveSizing(n: Node): { h: Sizing; v: Sizing } {
  const item = n.layout ?? NO_ITEM;
  let { sizingH: h, sizingV: v } = item;
  if (n.text) {
    const th: Sizing = n.text.resize === "autoWidth" ? "hug" : "fixed";
    const tv: Sizing = n.text.resize === "fixed" ? "fixed" : "hug";
    if (h !== "fill") h = th;
    if (v !== "fill") v = tv;
  }
  return { h, v };
}

export const hasAutoLayout = (n: Node | undefined): n is Node & { autoLayout: AutoLayout } => !!n && frameLike(n) && !!n.autoLayout;

/** The parent's auto layout, if the layer is placed by it (not absolute). */
export function flowParent(doc: Lookup, n: Node): (Node & { autoLayout: AutoLayout }) | null {
  const p = n.parent ? doc.get(n.parent) : undefined;
  return hasAutoLayout(p) ? p : null;
}

/** Layers that can be resized by layout: axis-aligned (±1 scale, no rotation) and not groups. */
function resizable(n: Node): boolean {
  const t = n.transform;
  return Math.abs(t.b) < 1e-9 && Math.abs(t.c) < 1e-9 && Math.abs(Math.abs(t.a) - 1) < 1e-9 && Math.abs(Math.abs(t.d) - 1) < 1e-9 && n.kind !== "group" && n.kind !== "booleanOp";
}

interface SizingOption {
  value: Sizing;
  label: string;
  /** Why it can't be chosen, if it can't. */
  disabled?: string;
}

/** Fixed / Hug / Fill for one axis of `n`, with the reason an option is unavailable. */
export function sizingOptions(doc: Lookup, n: Node, axis: "h" | "v"): SizingOption[] {
  const inFlow = !!flowParent(doc, n) && !n.layout?.absolute;
  const canHug = hasAutoLayout(n) || n.kind === "text";
  const word = axis === "h" ? "width" : "height";
  return [
    { value: "fixed", label: `Fixed ${word}` },
    { value: "hug", label: "Hug contents", disabled: canHug ? undefined : "Only auto layout frames and text can hug their contents" },
    { value: "fill", label: "Fill container", disabled: inFlow ? undefined : "Only layers inside auto layout can fill their container" },
  ];
}

/** One value for every node, or "mixed". */
export function same<T>(nodes: readonly Node[], get: (n: Node) => T): T | "mixed" {
  const first = get(nodes[0]!);
  return nodes.every((n) => Object.is(get(n), first)) ? first : "mixed";
}

/* ---------- Alignment (the 3×3 grid) ---------- */

const ALIGN: readonly ("start" | "center" | "end")[] = ["start", "center", "end"];

/** The cell (column, row: 0–2) that shows a flex auto layout's alignment. Baseline shows as start. */
export function alignCell(al: AutoLayout): { col: number; row: number } {
  const main = al.mainAlign === "spaceBetween" ? 0 : ALIGN.indexOf(al.mainAlign as "start");
  const cross = al.crossAlign === "baseline" ? 0 : ALIGN.indexOf(al.crossAlign as "start");
  return al.mode === "vertical" ? { col: cross, row: main } : { col: main, row: cross };
}

/** The settings a click on a cell sets. With gap Auto (space between) only the cross axis changes. */
export function alignFromCell(al: AutoLayout, col: number, row: number): { mainAlign?: MainAlign; crossAlign: CrossAlign } {
  const [main, cross] = al.mode === "vertical" ? [row, col] : [col, row];
  const crossAlign = al.mode === "horizontal" && al.crossAlign === "baseline" && cross === 0 ? "baseline" : ALIGN[cross]!;
  return al.mode !== "grid" && al.mainAlign === "spaceBetween" ? { crossAlign } : { mainAlign: ALIGN[main]!, crossAlign };
}

/* ---------- Constraints ---------- */

export const H_CONSTRAINTS: { value: Constraint; label: string }[] = [
  { value: "min", label: "Left" },
  { value: "max", label: "Right" },
  { value: "stretch", label: "Left & right" },
  { value: "center", label: "Center" },
  { value: "scale", label: "Scale" },
];

export const V_CONSTRAINTS: { value: Constraint; label: string }[] = [
  { value: "min", label: "Top" },
  { value: "max", label: "Bottom" },
  { value: "stretch", label: "Top & bottom" },
  { value: "center", label: "Center" },
  { value: "scale", label: "Scale" },
];

export const DEFAULT_CONSTRAINTS: Constraints = { horizontal: "min", vertical: "min" };

/** Whether constraints apply to `n`: its parent is a frame and doesn't place it by auto layout. */
export function constrainable(doc: Lookup, n: Node): boolean {
  const p = n.parent ? doc.get(n.parent) : undefined;
  return !!p && frameLike(p) && (!p.autoLayout || !!n.layout?.absolute);
}

/**
 * Clicking an edge of the constraints widget (Figma): picks that edge; with Shift, toggles it
 * together with the opposite edge (both = stretch). The center line picks center.
 */
export function constraintFromWidget(current: Constraint, edge: "min" | "max" | "center", shift: boolean): Constraint {
  if (edge === "center") return "center";
  if (!shift) return edge;
  const other = edge === "min" ? "max" : "min";
  if (current === "stretch") return other;
  if (current === other) return "stretch";
  return edge;
}

/** Where a child box goes when its frame is resized from `old` to `next` (docs/07 table) — the
 * same math as `vangogh_layout::apply_constraints`, for live previews. */
export function constrainedBox(
  old: { w: number; h: number },
  next: { w: number; h: number },
  box: { x: number; y: number; w: number; h: number },
  c: Constraints,
): { x: number; y: number; w: number; h: number } {
  const axis = (k: Constraint, pos: number, size: number, from: number, to: number): [number, number] => {
    switch (k) {
      case "min":
        return [pos, size];
      case "max":
        return [pos + (to - from), size];
      case "stretch":
        return [pos, Math.max(0, size + (to - from))];
      case "center":
        return [pos + (to - from) / 2, size];
      case "scale": {
        const f = from === 0 ? 1 : to / from;
        return [pos * f, size * f];
      }
    }
  };
  const [x, w] = axis(c.horizontal, box.x, box.w, old.w, next.w);
  const [y, h] = axis(c.vertical, box.y, box.h, old.h, next.h);
  return { x, y, w, h };
}

type Tree = Lookup & { children(id: NodeId): readonly NodeId[] };

function previewDimension(c: Node, axis: "w" | "h", value: number, sizing?: Sizing, min = 0, max = Infinity) {
  const stored = c.size[axis];
  if (value === stored || sizing === "hug" || c.boundVariables?.[axis === "w" ? "size.w" : "size.h"]) return stored;
  return Math.max(min, Math.min(max, value));
}

/**
 * Live preview of resizing frame or group `id` from `old` to `next`: where its children go by
 * their constraints (frames without auto layout: every child; auto-layout frames: absolute
 * children) or, in a group, scaled into the new box. The WASM pass handles flow.
 * Text keeps its last measured height until the renderer lays it out again.
 */
export function constraintOverrides(
  doc: Tree,
  id: NodeId,
  old: { w: number; h: number },
  next: { w: number; h: number },
  out: Record<NodeId, { transform: Node["transform"]; size: Node["size"] }> = {},
  ignore = false,
): Record<NodeId, { transform: Node["transform"]; size: Node["size"] }> {
  const n = doc.get(id);
  const group = n?.kind === "group" || n?.kind === "booleanOp";
  if (!n || (old.w === next.w && old.h === next.h)) return out;
  if (group ? old.w <= 0 || old.h <= 0 : ignore || !frameLike(n)) return out;
  for (const cid of doc.children(id)) {
    const c = doc.get(cid);
    if (!c || (!group && !c.constraints) || (n.autoLayout && !c.layout?.absolute)) continue;
    const box = boundsOf(c.transform, c.size.w, c.size.h);
    // A group is as big as what it holds: resizing it scales its layers (`scale_group`, 1793530).
    const to = constrainedBox(old, next, box, group ? SCALE : (c.constraints ?? DEFAULT_CONSTRAINTS));
    const t = c.transform;
    const moved = { ...t, e: t.e + to.x - box.x, f: t.f + to.y - box.y };
    if (resizable(c)) {
      const hug = (c.text || c.autoLayout) && effectiveSizing(c);
      const limits = group ? undefined : c.layout;
      const size = {
        w: previewDimension(c, "w", to.w, hug?.h, limits?.minW, limits?.maxW),
        h: previewDimension(c, "h", to.h, hug?.v, limits?.minH, limits?.maxH),
      };
      out[cid] = { transform: { ...t, e: t.a > 0 ? to.x : to.x + size.w, f: t.d > 0 ? to.y : to.y + size.h }, size };
      constraintOverrides(doc, cid, c.size, size, out, ignore);
    } else if (group && (c.kind === "group" || c.kind === "booleanOp") && t.a === 1 && t.b === 0 && t.c === 0 && t.d === 1) {
      // Nested groups scale too (the server refits them around their scaled layers).
      const size = { w: to.w, h: to.h };
      out[cid] = { transform: moved, size };
      constraintOverrides(doc, cid, c.size, size, out, ignore);
    } else {
      out[cid] = { transform: moved, size: c.size };
    }
  }
  return out;
}

const SCALE: Constraints = { horizontal: "scale", vertical: "scale" };
