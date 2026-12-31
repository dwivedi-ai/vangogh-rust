import { create } from "zustand";
import { persist } from "zustand/middleware";

/*
 * View settings (Figma's View menu / zoom-and-view options), kept per browser:
 * - Rulers (⇧R), off by default; guides show with them.
 * - Layout guides (⌃G on macOS, Ctrl+⇧4 elsewhere), on by default.
 * - Snap to pixel grid (⇧⌘' / Ctrl+⇧'), on by default: moves and resizes land on whole pixels
 *   (frames and sections always do, as in Figma).
 * Plus the guide selected on the canvas (Delete removes it).
 */
interface SelectedGuide {
  /** The page or frame keeping it. */
  owner: string;
  index: number;
}

interface ViewState {
  rulers: boolean;
  layoutGrids: boolean;
  snapToPixelGrid: boolean;
  selectedGuide: SelectedGuide | null;
  toggleRulers: () => void;
  toggleLayoutGrids: () => void;
  toggleSnapToPixelGrid: () => void;
  selectGuide: (g: SelectedGuide | null) => void;
}

export const useView = create<ViewState>()(
  persist(
    (set) => ({
      rulers: false,
      layoutGrids: true,
      snapToPixelGrid: true,
      selectedGuide: null,
      toggleRulers: () => set((s) => ({ rulers: !s.rulers, selectedGuide: null })),
      toggleLayoutGrids: () => set((s) => ({ layoutGrids: !s.layoutGrids })),
      toggleSnapToPixelGrid: () => set((s) => ({ snapToPixelGrid: !s.snapToPixelGrid })),
      selectGuide: (selectedGuide) => set({ selectedGuide }),
    }),
    { name: "vangogh.view", partialize: (s) => ({ rulers: s.rulers, layoutGrids: s.layoutGrids, snapToPixelGrid: s.snapToPixelGrid }) },
  ),
);

/** Snap to pixel grid, read where a store hook can't be (gestures, snapping). */
export const pixelSnap = (): boolean => useView.getState().snapToPixelGrid;
