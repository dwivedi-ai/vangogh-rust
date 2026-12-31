import { editorMetrics, maxWidthQuery } from "@vangogh/ui";
import { useSyncExternalStore } from "react";
import { toolsInSet, type ToolbarSet } from "./toolbar";
import type { ToolId } from "./tools";

/*
 * The tool dock as space contracts (Atelier E-01b, 552:99, 554:1). Targets never shrink to fit more
 * commands; the dock keeps fewer tools and the rest of the set moves into More tools.
 *
 * - full:    the set as configured (labels drop out in narrow containers through CSS).
 * - touch:   phone width — five 44 px tools, More tools and Ask AI.
 * - minimal: a drawer overlays the canvas — Move, Comment, More tools and Ask AI.
 */

export type DockTier = "full" | "touch" | "minimal";
type Drawer = "left" | "right" | null;

/** Whether the open drawer covers the canvas: Layers at ≤ editor-narrow, the inspector at ≤ editor-small. */
export const drawerOverlays = (drawer: Drawer, narrow: boolean, small: boolean) => (drawer === "left" && narrow) || (drawer === "right" && small);

export function dockTier({ narrow, small, drawer }: { narrow: boolean; small: boolean; drawer: Drawer }): DockTier {
  if (drawerOverlays(drawer, narrow, small)) return "minimal";
  return small ? "touch" : "full";
}

const PRIMARY: Record<Exclude<DockTier, "full">, readonly ToolId[]> = {
  touch: ["move", "hand", "frame", "text", "comment"],
  minimal: ["move", "comment"],
};
/** Listed in More tools after any dropped phone tools, in this order, when the set has them (Atelier 554:70). */
const FEATURED: readonly ToolId[] = ["rect", "ellipse", "pen", "pencil", "image"];
const AI: ToolId = "ask-ai";

interface CompactDock {
  /** Tools shown as targets, in order. */
  tools: ToolId[];
  /** First entries of More tools. */
  featured: ToolId[];
  /** Every other tool of the set, under More tools ▸ Other tools. */
  rest: ToolId[];
  /** Ask AI, last in the dock, when the set has it. */
  ai: ToolId | null;
}

export function compactDock(set: ToolbarSet, tier: Exclude<DockTier, "full">): CompactDock {
  const all = toolsInSet(set);
  const has = new Set(all);
  const ai = has.has(AI) ? AI : null;
  const want = PRIMARY[tier];
  const tools = want.filter((id) => has.has(id));
  // A custom set without some of them: fill with its own tools, in its order.
  for (const id of all) {
    if (tools.length >= want.length) break;
    if (id !== AI && id !== "toolbar-settings" && !tools.includes(id)) tools.push(id);
  }
  const remaining = all.filter((id) => id !== AI && !tools.includes(id));
  // Phone tools a smaller dock had to drop come first, then the drawing tools.
  const featured = [...PRIMARY.touch, ...FEATURED].filter((id) => remaining.includes(id));
  return { tools, featured, rest: remaining.filter((id) => !featured.includes(id)), ai };
}

function useMaxWidth(width: number): boolean {
  return useSyncExternalStore(
    (change) => {
      const q = maxWidthQuery(width);
      q.addEventListener("change", change);
      return () => q.removeEventListener("change", change);
    },
    () => maxWidthQuery(width).matches,
    () => false,
  );
}

/** Editor width modes: Layers becomes a drawer at ≤ editor-narrow, the inspector at ≤ editor-small. */
export function useEditorWidth(): { narrow: boolean; small: boolean } {
  return { narrow: useMaxWidth(editorMetrics.narrow), small: useMaxWidth(editorMetrics.small) };
}
