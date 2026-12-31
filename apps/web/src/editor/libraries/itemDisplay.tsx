import type { LibraryItem, LibraryItemKind } from "@vangogh/engine";
import { IconComponent, IconComponentSet, IconPalette, IconVariable } from "@vangogh/ui/icons";
import type { ReactNode } from "react";

/** "4 components · 2 styles · 30 variables" */
export function itemCounts(items: readonly LibraryItem[]): string {
  const n = { component: 0, style: 0, variable: 0 };
  for (const i of items) n[i.kind === "componentSet" ? "component" : i.kind] += 1;
  const parts = (["component", "style", "variable"] as const).filter((k) => n[k]).map((k) => `${n[k]} ${k}${n[k] === 1 ? "" : "s"}`);
  return parts.join(" · ") || "No items";
}

export function kindIcon(kind: LibraryItemKind): ReactNode {
  if (kind === "componentSet") return <IconComponentSet />;
  if (kind === "component") return <IconComponent />;
  if (kind === "variable") return <IconVariable />;
  return <IconPalette />;
}
