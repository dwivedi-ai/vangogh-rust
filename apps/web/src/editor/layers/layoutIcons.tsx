import { IconColumn, IconGrid, IconRow, IconWrap } from "@vangogh/ui/icons";
import type { AutoLayout } from "@vangogh/engine";

/** The auto-layout flow as a layer icon (I-01 Layout: row, column, wrap, grid), distinct from a plain frame. */
export function autoLayoutIcon(al: AutoLayout) {
  if (al.mode === "grid") return <IconGrid />;
  if (al.wrap) return <IconWrap />;
  return al.mode === "vertical" ? <IconColumn /> : <IconRow />;
}

/** Words for the flow (tooltips, accessible names). */
export function autoLayoutLabel(al: AutoLayout): string {
  if (al.mode === "grid") return "Grid auto layout";
  const axis = al.mode === "vertical" ? "Vertical" : "Horizontal";
  return `${axis} auto layout${al.wrap ? ", wrapping" : ""}`;
}
