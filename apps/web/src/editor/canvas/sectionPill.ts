import type { Color, NodeId, Paint } from "@vangogh/engine";
import { colorToCss, paintColor } from "../paint/color";
import { worldBounds, type Overrides, type SceneDoc } from "../doc/geometry";

/** The name pill's height, its gap above a top-level section, and its inset in a nested one (screen px). */
export const PILL_H = 22;
export const PILL_GAP = 6;
export const PILL_INSET = 6;

interface PillPlacement {
  /** Top-left, in canvas px. */
  x: number;
  y: number;
  maxWidth: number;
  /** Above the section (its parent is a page), not inside it. */
  outside: boolean;
}

/**
 * Where a section's name pill goes (Figma, docs/research/figma-sections.md §1): a section on a page
 * has it above its top edge, left edges aligned, at most as wide as the section; a section in a
 * section has it inside its top-left corner (and may cover frame labels there, as in Figma).
 */
export function sectionPillPlacement(doc: SceneDoc, id: NodeId, viewport: { zoom: number; panX: number; panY: number }, ov?: Overrides): PillPlacement | null {
  const n = doc.get(id);
  if (!n) return null;
  const b = worldBounds(doc, id, ov);
  const x = b.x * viewport.zoom + viewport.panX;
  const y = b.y * viewport.zoom + viewport.panY;
  const w = b.w * viewport.zoom;
  const outside = !!n.parent && doc.get(n.parent)?.kind === "page";
  return outside
    ? { x, y: y - PILL_GAP - PILL_H, maxWidth: Math.max(24, w), outside }
    : { x: x + PILL_INSET, y: y + PILL_INSET, maxWidth: Math.max(24, w - 2 * PILL_INSET), outside };
}

/** WCAG relative luminance of an sRGB colour. */
function luminance(c: Color): number {
  const lin = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
}

/**
 * The pill's colours from the section's fill (Figma): its topmost visible fill, a border a step
 * darker, and black or white text by the fill's luminance. Null without a visible fill (the
 * default look then).
 */
export function sectionPillColors(fills: readonly Paint[]): { background: string; border: string; text: string } | null {
  const top = [...fills].reverse().find((p) => p.visible);
  if (!top) return null;
  const c = { ...paintColor(top), a: 1 };
  const darker = { r: c.r * 0.8, g: c.g * 0.8, b: c.b * 0.8, a: 1 };
  // Light fills get dark text, dark ones white (ties go white: the canvas is dark).
  const light = luminance(c) > 0.5;
  return { background: colorToCss(c), border: colorToCss(darker), text: light ? "rgb(0 0 0 / 0.9)" : "rgb(255 255 255)" };
}
