import { ROOT_ID, type ColorProfile, type DocMirror } from "@vangogh/engine";
import { create } from "zustand";
import { persist } from "zustand/middleware";
import { setColorProfile } from "../paint/color";
import { useDoc } from "../doc/useFileSync";

/*
 * View settings for how the canvas draws (View menu), kept across sessions like Figma's:
 * the pixel grid at high zoom (⌘', on by default) and pixel preview (⌃P).
 */

/** Zoom from which the pixel grid shows (Figma: 800 %). */
export const PIXEL_GRID_ZOOM = 8;

interface RenderSettings {
  pixelGrid: boolean;
  pixelPreview: boolean;
  togglePixelGrid: () => void;
  togglePixelPreview: () => void;
}

export const useRenderSettings = create<RenderSettings>()(
  persist(
    (set) => ({
      pixelGrid: true,
      pixelPreview: false,
      togglePixelGrid: () => set((s) => ({ pixelGrid: !s.pixelGrid })),
      togglePixelPreview: () => set((s) => ({ pixelPreview: !s.pixelPreview })),
    }),
    { name: "vangogh.render", partialize: (s) => ({ pixelGrid: s.pixelGrid, pixelPreview: s.pixelPreview }) },
  ),
);

/** A document's colour profile (P3.8b; File ▸ Colour profile). */
export const colorProfileOf = (doc: DocMirror): ColorProfile => doc.get(ROOT_ID)?.document?.colorProfile ?? "srgb";

/**
 * The open document's colour profile, applied to CSS colours (`colorToCss`) as it's read:
 * swatches, pickers and the SVG export show the document's values in its colour space.
 */
export function useColorProfile(): ColorProfile {
  const profile = useDoc((s) => (s.doc ? colorProfileOf(s.doc) : "srgb"));
  setColorProfile(profile);
  return profile;
}
