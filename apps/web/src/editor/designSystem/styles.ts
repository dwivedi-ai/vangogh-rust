import type { DocMirror, Node, NodeId, StyleRefs, StyleType } from "@vangogh/engine";
import { paintToCss, visiblePaints } from "../paint/color";
import { definitionsOf } from "./variables";

/*
 * Styles (Figma § 6; docs/08): fill (also used for strokes), text, effect and layout guide
 * styles in the `definitions` subtree; layers link them per slot (`styles.fill|stroke|text|
 * effect|grid`). Pure helpers, tested in styles.test.ts.
 */

export type StyleSlot = keyof StyleRefs;

export const SLOT_TYPE: Record<StyleSlot, StyleType> = { fill: "fill", stroke: "fill", text: "text", effect: "effect", grid: "grid" };

/** The Local styles list's groups, in Figma's order. */
export const STYLE_GROUPS: readonly { type: StyleType; label: string; noun: string }[] = [
  { type: "text", label: "Text styles", noun: "text style" },
  { type: "fill", label: "Color styles", noun: "color style" },
  { type: "effect", label: "Effect styles", noun: "effect style" },
  { type: "grid", label: "Layout guide styles", noun: "layout guide style" },
];

export function stylesOf(doc: DocMirror, type?: StyleType): Node[] {
  return definitionsOf(doc, "style").filter((s) => s.style && (!type || s.style.styleType === type));
}

/** The style linked in `slot` on every layer, "mixed" when they differ, null when none is. */
export function linkedStyle(nodes: readonly Node[], slot: StyleSlot): NodeId | "mixed" | null {
  const ids = nodes.map((n) => n.styles?.[slot] ?? null);
  if (!ids.some((id) => id)) return null;
  return ids.every((id) => id === ids[0]) ? ids[0]! : "mixed";
}

/** A CSS background previewing a style (fill styles: their paints; others: none). */
export function styleSwatch(style: Node): string | undefined {
  const data = style.style;
  if (data?.styleType !== "fill" || !data.paints?.length) return undefined;
  const paints = visiblePaints(data.paints);
  // Top paint last in the list, first in CSS.
  return [...paints].reverse().map((p) => paintToCss(p, { w: 16, h: 16 })).join(", ") || undefined;
}

/** "16 / 24 · 600": a text style's size, line height and weight, as Figma's picker shows them. */
export function textStyleDetail(style: Node): string {
  const t = style.style?.text;
  if (!t) return "";
  const lh = t.lineHeight === undefined ? "Auto" : typeof t.lineHeight === "number" ? `${Math.round(t.lineHeight * 100) / 100}` : `${Math.round(t.lineHeight.value)}%`;
  return `${Math.round(t.fontSize * 100) / 100}/${lh}`;
}

/** Whether a layer can take a style in `slot` (text styles: text layers; grids: frames). */
export function slotFits(node: Node, slot: StyleSlot): boolean {
  if (slot === "text") return node.kind === "text";
  if (slot === "grid") return ["frame", "component", "instance"].includes(node.kind);
  return true;
}
