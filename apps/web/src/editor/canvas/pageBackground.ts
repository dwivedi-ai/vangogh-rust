import type { Color, NodeId } from "@vangogh/engine";
import { parseCssColor } from "../../lib/colorMath";
import { usePreview } from "../doc/preview";
import { useDoc } from "../doc/useFileSync";

/** The app theme's canvas colour, which a page without a colour of its own shows. */
export function themeCanvasColor(): Color | undefined {
  return parseCssColor(getComputedStyle(document.documentElement).getPropertyValue("--ui-canvas")) ?? undefined;
}

/** The page colour as drawn, including a live preview of a change. */
export function usePageBackground(pageId: NodeId | null | undefined): Color | undefined {
  const doc = useDoc((s) => (pageId ? s.doc?.get(pageId)?.page?.background : undefined));
  return usePreview((s) => (pageId ? s.overrides[pageId]?.page?.background : undefined)) ?? doc;
}

/**
 * Labels, handles and empty-state text sit on the page colour, which is document content. When that
 * colour contrasts with the app theme (a dark page in the Light theme), the canvas takes the theme
 * matching the page so its chrome stays legible. Undefined when the app theme already suits it.
 */
export function canvasTheme(background: Color | undefined, theme: string, density: string): string | undefined {
  if (!background || background.a < 0.5) return undefined;
  const lin = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  const dark = 0.2126 * lin(background.r) + 0.7152 * lin(background.g) + 0.0722 * lin(background.b) < 0.18;
  const appDark = theme !== "light";
  if (dark === appDark) return undefined;
  return (dark ? "dark" : "light") + (density === "compact" ? " compact" : "");
}
