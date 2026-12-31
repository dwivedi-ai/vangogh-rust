import type { Color, Node, NodeId, TextRun } from "@vangogh/engine";
import { colorToHex } from "./color";
import { to255 } from "../../lib/colorMath";
import type { NodeOverride, SceneDoc } from "../doc/geometry";

/*
 * Selection colors (P3.8, Figma's section of the same name): every color used in the selection
 * and inside it — solid fills and strokes, gradient stops, shadow colors, parts of a text — and how to
 * recolor one everywhere at once (the client-side preview of `node.replaceColor`).
 */

/** "#RRGGBB" or "#RRGGBBAA" — the identity a color has here and in `node.replaceColor`. */
export function hex8(c: Color): string {
  const a = to255(c.a);
  return a >= 255 ? colorToHex(c) : `${colorToHex(c)}${a.toString(16).padStart(2, "0").toUpperCase()}`;
}

interface UsedColor {
  hex: string;
  color: Color;
  /** How many places use it. */
  count: number;
}

function* subtreeNodes(doc: SceneDoc & { subtree?: (id: NodeId) => NodeId[] }, ids: readonly NodeId[]): Generator<Node> {
  const seen = new Set<NodeId>();
  const stack = [...ids];
  while (stack.length) {
    const id = stack.pop()!;
    if (seen.has(id)) continue;
    seen.add(id);
    const n = doc.get(id);
    if (!n) continue;
    yield n;
    // A boolean group draws with its own paints: its shapes' colors don't show.
    if (n.kind !== "booleanOp") stack.push(...doc.children(id));
  }
}

/**
 * The runs of a text whose parts have their own colors, else none. A text property gives an
 * instance's text its main's parts: they change only there (`node.replaceColor` skips the same).
 */
export function coloredRuns(n: Node): TextRun[] {
  if (n.instanceSource && n.componentPropertyReferences?.characters) return [];
  const runs = n.text?.runs ?? [];
  return runs.some((r) => r.style.fills) ? runs : [];
}

function colorsOf(n: Node): Color[] {
  const out: Color[] = [];
  const parts = coloredRuns(n).flatMap((r) => r.style.fills ?? []);
  for (const p of [...n.fills, ...n.strokes, ...parts]) {
    if (!p.visible) continue;
    if (p.type === "solid") out.push(p.color);
    else if (p.type === "gradient") out.push(...p.stops.map((s) => s.color));
  }
  for (const e of n.effects ?? []) if (e.visible && (e.type === "dropShadow" || e.type === "innerShadow")) out.push(e.color);
  return out;
}

/** Colors used in and inside the selection, most used first (then in document order). */
export function selectionColors(doc: SceneDoc, ids: readonly NodeId[]): UsedColor[] {
  const map = new Map<string, UsedColor>();
  for (const n of subtreeNodes(doc, ids)) {
    for (const c of colorsOf(n)) {
      const hex = hex8(c);
      const e = map.get(hex);
      if (e) e.count += 1;
      else map.set(hex, { hex, color: c, count: 1 });
    }
  }
  // Ties keep document order, so recoloring one doesn't reshuffle the list under the picker.
  return [...map.values()].sort((a, b) => b.count - a.count);
}

/** Overrides that show `from` replaced by `to` everywhere inside the selection. */
export function recolorPatch(doc: SceneDoc, ids: readonly NodeId[], from: string, to: Color): Record<NodeId, NodeOverride> {
  const swap = (c: Color) => (hex8(c) === from ? to : c);
  const patch: Record<NodeId, NodeOverride> = {};
  for (const n of subtreeNodes(doc, ids)) {
    if (!colorsOf(n).some((c) => hex8(c) === from)) continue;
    const paints = (list: Node["fills"]) =>
      list.map((p) => (p.type === "solid" ? { ...p, color: swap(p.color) } : p.type === "gradient" ? { ...p, stops: p.stops.map((s) => ({ ...s, color: swap(s.color) })) } : p));
    const runs = coloredRuns(n);
    patch[n.id] = {
      fills: paints(n.fills),
      strokes: paints(n.strokes),
      ...(n.text && runs.length ? { text: { ...n.text, runs: runs.map((r) => (r.style.fills ? { ...r, style: { ...r.style, fills: paints(r.style.fills) } } : r)) } } : {}),
      ...(n.effects ? { effects: n.effects.map((e) => (e.type === "dropShadow" || e.type === "innerShadow" ? { ...e, color: swap(e.color) } : e)) } : {}),
    };
  }
  return patch;
}
