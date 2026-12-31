import type { Affine, Node, NodeId, Rect, Size } from "@vangogh/engine";
import { pixelSnap } from "../viewState";

/*
 * Pure builders that turn editor gestures into registered commands (`GET /api/commands`).
 * Every gesture commits exactly one command, so one gesture = one undo step.
 */

export interface Command {
  command: string;
  args: Record<string, unknown>;
}

/** Whole pixels unless View ▸ Snap to pixel grid is off (UF1.14). */
const round = (v: number) => (pixelSnap() ? Math.round(v) : Math.round(v * 100) / 100);

/** Drag-to-move / nudge: one `node.translate` in page space, or nothing for a zero move. */
export function translateCommand(ids: readonly NodeId[], dx: number, dy: number): Command | null {
  if (!ids.length || (dx === 0 && dy === 0)) return null;
  return { command: "node.translate", args: { ids: [...ids], dx, dy } };
}

const NUDGE: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };

/** An arrow key's move: the small nudge, or the big one with ⇧ (Settings → Keyboard; Figma 1 / 10 px). */
export function nudgeDelta(key: string, shift: boolean, amounts = { small: 1, big: 10 }): { dx: number; dy: number } | null {
  const d = NUDGE[key];
  if (!d) return null;
  const step = shift ? amounts.big : amounts.small;
  return { dx: d[0] * step, dy: d[1] * step };
}

export type Handle = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";

export interface ResizeModifiers {
  /** Keep the aspect ratio. */
  shift?: boolean;
  /** Resize around the center. */
  alt?: boolean;
  /** Clamp at 1×1 instead of flipping when a handle crosses the opposite edge. */
  noFlip?: boolean;
  /** Children of a resized frame stay put instead of following their constraints (hold ⌘/Ctrl, Figma). */
  ignoreConstraints?: boolean;
}

/** A resize result: the new box in the node's current local axes, and whether it was mirrored. */
export interface ResizeBox extends Rect {
  flipX?: boolean;
  flipY?: boolean;
}

/**
 * New local box for a resize-handle drag. `d` is the pointer offset in the node's local axes.
 * The result is relative to the node's current origin and never smaller than 1×1. Dragging a
 * handle across the opposite edge flips the layer on that axis (Figma), unless `noFlip`.
 */
export function resizeRect(handle: Handle, size: Size, d: { x: number; y: number }, mods: ResizeModifiers = {}): ResizeBox {
  const k = mods.alt ? 2 : 1;
  const ex = handle.includes("w") ? -1 : handle.includes("e") ? 1 : 0;
  const ey = handle.includes("n") ? -1 : handle.includes("s") ? 1 : 0;
  // Signed sizes: negative = the handle crossed the opposite edge (or the center, with Alt).
  let w = size.w + ex * d.x * k;
  let h = size.h + ey * d.y * k;
  if (mods.shift && size.w > 0 && size.h > 0) {
    const sx = w / size.w;
    const sy = h / size.h;
    if (ex && ey) {
      // Corner: follow whichever axis moved more, relative to its size; keep each axis' side.
      const s = Math.max(Math.abs(sx), Math.abs(sy));
      w = (sx < 0 ? -s : s) * size.w;
      h = (sy < 0 ? -s : s) * size.h;
    } else if (ex) h = Math.abs(sx) * size.h;
    else w = Math.abs(sy) * size.w;
  }
  const flipX = !mods.noFlip && w < 0;
  const flipY = !mods.noFlip && h < 0;
  // Only the axes the gesture touches are rounded, so a fractional size elsewhere is kept.
  const touchesW = ex !== 0 || !!mods.shift;
  const touchesH = ey !== 0 || !!mods.shift;
  w = touchesW ? Math.max(1, round(mods.noFlip ? w : Math.abs(w))) : size.w;
  h = touchesH ? Math.max(1, round(mods.noFlip ? h : Math.abs(h))) : size.h;
  const place = (e: number, full: number, len: number, flipped: boolean): number => {
    if (mods.alt) return (full - len) / 2;
    if (e < 0) return flipped ? full : full - len;
    if (e > 0) return flipped ? -len : 0;
    return mods.shift ? (full - len) / 2 : 0;
  };
  const box: ResizeBox = { x: round(place(ex, size.w, w, flipX)), y: round(place(ey, size.h, h, flipY)), w, h };
  if (flipX) box.flipX = true;
  if (flipY) box.flipY = true;
  return box;
}

/** The transform after moving a node's local origin to (x, y) in its own axes. */
export function shiftOrigin(t: Affine, x: number, y: number): Affine {
  return { ...t, e: t.e + t.a * x + t.c * y, f: t.f + t.b * x + t.d * y };
}

/** The node's transform for a resize box: origin moved to the box, mirrored on flipped axes. */
export function boxTransform(t: Affine, r: ResizeBox): Affine {
  const m = shiftOrigin(t, r.flipX ? r.x + r.w : r.x, r.flipY ? r.y + r.h : r.y);
  const neg = (v: number) => -v || 0; // no -0 in documents
  return {
    ...m,
    a: r.flipX ? neg(m.a) : m.a,
    b: r.flipX ? neg(m.b) : m.b,
    c: r.flipY ? neg(m.c) : m.c,
    d: r.flipY ? neg(m.d) : m.d,
  };
}

/**
 * Commit a resize. Growing from the top-left corner is a plain `node.resize`; anything that also
 * moves the origin (or flips) sets size and transform together, so the gesture stays one undo step.
 */
export function resizeCommand(node: Node, r: ResizeBox, ignoreConstraints = false): Command | null {
  const moves = r.x !== 0 || r.y !== 0 || !!r.flipX || !!r.flipY;
  if (!moves && r.w === node.size.w && r.h === node.size.h) return null;
  const properties: Record<string, unknown> = {};
  if (node.kind === "text" && node.text && node.text.resize !== "fixed") {
    // Dragging a text box's height fixes it; dragging only its width makes it wrap.
    properties["text.resize"] = r.h !== node.size.h ? "fixed" : "autoHeight";
  }
  // Both apply the children's constraints (and make hugging/filling axes fixed).
  const ignore = ignoreConstraints ? { ignoreConstraints: true } : {};
  if (!Object.keys(properties).length) {
    if (!moves) return { command: "node.resize", args: { ids: [node.id], w: r.w, h: r.h, ...ignore } };
    return { command: "node.setGeometry", args: { items: [{ id: node.id, transform: boxTransform(node.transform, r), size: { w: r.w, h: r.h } }], ...ignore } };
  }
  properties.size = { w: r.w, h: r.h };
  if (moves) properties.transform = boxTransform(node.transform, r);
  return { command: "node.setProperties", args: { ids: [node.id], properties } };
}

/** Panel X or Y. One layer → `node.setPosition`; several → set that coordinate on all at once. */
export function positionCommand(ids: readonly NodeId[], axis: "x" | "y", value: number): Command | null {
  if (!ids.length) return null;
  if (ids.length === 1) return { command: "node.setPosition", args: { id: ids[0], [axis]: value } };
  return { command: "node.setProperties", args: { ids: [...ids], properties: { [axis === "x" ? "transform.e" : "transform.f"]: value } } };
}

export function sizeCommand(ids: readonly NodeId[], axis: "w" | "h", value: number): Command | null {
  if (!ids.length || !(value >= 1)) return null;
  return { command: "node.resize", args: { ids: [...ids], [axis]: value } };
}

export type AlignEdge = "left" | "horizontalCenter" | "right" | "top" | "verticalCenter" | "bottom";

/** Figma's Alt+A/D/W/S/H/V. */
export const ALIGN_KEYS: Record<string, AlignEdge> = { a: "left", d: "right", w: "top", s: "bottom", h: "horizontalCenter", v: "verticalCenter" };

/** Align the layers to their combined bounds, or (`toParent`, ⇧-click; always for one layer) to each one's parent. */
export function alignCommand(ids: readonly NodeId[], edge: AlignEdge, toParent = false): Command | null {
  return ids.length ? { command: "node.align", args: { ids: [...ids], edge, ...(toParent ? { toParent: true } : {}) } } : null;
}

export type ReorderDirection = "forward" | "backward" | "front" | "back";

export function reorderCommand(ids: readonly NodeId[], direction: ReorderDirection): Command | null {
  return ids.length ? { command: "node.reorder", args: { ids: [...ids], direction } } : null;
}

/** The server places top-level frames together beside the selection. Other layers duplicate in place. */
export function duplicateCommand(nodes: readonly Node[], isScreen: (n: Node) => boolean): Command | null {
  if (!nodes.length) return null;
  const ids = nodes.map((n) => n.id);
  return { command: "node.duplicate", args: nodes.every(isScreen) ? { ids, beside: true } : { ids, dx: 0, dy: 0 } };
}

/** Rect drawn by a creation drag: Shift = square, Alt = from the center. Page space. */
export function dragRect(start: { x: number; y: number }, end: { x: number; y: number }, mods: ResizeModifiers = {}): Rect {
  let dx = end.x - start.x;
  let dy = end.y - start.y;
  if (mods.shift) {
    const s = Math.max(Math.abs(dx), Math.abs(dy));
    dx = Math.sign(dx || 1) * s;
    dy = Math.sign(dy || 1) * s;
  }
  if (mods.alt) return { x: start.x - Math.abs(dx), y: start.y - Math.abs(dy), w: Math.abs(dx) * 2, h: Math.abs(dy) * 2 };
  return { x: Math.min(start.x, start.x + dx), y: Math.min(start.y, start.y + dy), w: Math.abs(dx), h: Math.abs(dy) };
}

export type ShapeTool = "rect" | "ellipse" | "polygon" | "star" | "frame" | "section" | "slice";

const SHAPE_COMMAND: Record<ShapeTool, string> = {
  rect: "shape.createRectangle",
  ellipse: "shape.createEllipse",
  polygon: "shape.createPolygon",
  star: "shape.createStar",
  frame: "frame.create",
  section: "section.create",
  slice: "slice.create",
};

/**
 * Create a rectangle, ellipse, polygon, star or frame at a rect given in the parent's local
 * coordinates; `position` = its place in the parent's auto-layout flow (`creationSlot`).
 */
export function createShapeCommand(tool: ShapeTool, parent: NodeId, r: Rect, position?: number | null, wrap?: readonly NodeId[]): Command {
  // Sections always land on whole pixels (Figma).
  const px = tool === "section" ? Math.round : round;
  const geom: Record<string, unknown> = { parent, x: px(r.x), y: px(r.y), w: Math.max(1, px(r.w)), h: Math.max(1, px(r.h)) };
  // A section drawn around layers takes them in (P4.5c).
  if (tool === "section" && wrap?.length) geom.ids = [...wrap];
  // Sections and slices have no place in an auto-layout flow.
  const flow = position !== undefined && position !== null && tool !== "section" && tool !== "slice";
  return { command: SHAPE_COMMAND[tool], args: flow ? { ...geom, position } : geom };
}

/**
 * The empty text layer the Text tool creates on its click (auto width) or drag (a fixed box `w` ×
 * `h`), at a top-left given in the parent's local coordinates; typing then fills it in.
 */
export function newTextCommand(parent: NodeId, at: { x: number; y: number }, opts: { box?: { w: number; h: number } | null; position?: number | null } = {}): Command {
  const args: Record<string, unknown> = { parent, x: round(at.x), y: round(at.y), characters: "" };
  if (opts.box) {
    args.w = Math.max(1, round(opts.box.w));
    args.h = Math.max(1, round(opts.box.h));
  }
  if (opts.position !== undefined && opts.position !== null) args.position = opts.position;
  return { command: "text.create", args };
}

/** A frame drawn by hand starts white, as in Figma, so it shows on the canvas. Agents choose their own. */
export const DRAWN_FRAME_FILL = "#FFFFFF";

/**
 * A frame drawn with the Frame tool, at a rect in the parent's local coordinates: on a page a
 * plain top-level frame (`topLevel`; screens come from device presets), `wrap` = layers drawn
 * around (they move into it), `position` = its place in an auto-layout flow.
 */
export function createFrameCommand(
  parent: NodeId,
  r: Rect,
  opts: { topLevel?: boolean; wrap?: readonly NodeId[]; position?: number | null; name?: string } = {},
): Command {
  // Frames always land on whole pixels (Figma).
  const args: Record<string, unknown> = { parent, x: Math.round(r.x), y: Math.round(r.y), w: Math.max(1, Math.round(r.w)), h: Math.max(1, Math.round(r.h)), fill: DRAWN_FRAME_FILL };
  if (opts.topLevel) args.screen = false;
  if (opts.wrap?.length) args.wrap = [...opts.wrap];
  if (opts.position !== undefined && opts.position !== null) args.position = opts.position;
  if (opts.name) args.name = opts.name;
  return { command: "frame.create", args };
}
