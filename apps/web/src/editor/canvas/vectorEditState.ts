import { create } from "zustand";

/**
 * Vector edit mode's shared state: which edit tool is active (Figma's edit toolbar: Move V,
 * Lasso Q, Paint bucket ⇧B; the Pen is the editor's own tool) and the selected points, which
 * the right panel's point settings (corner radius) act on.
 */
type VectorEditTool = "move" | "lasso" | "paint";

export const useVectorEdit = create<{
  tool: VectorEditTool;
  sel: number[];
  setTool: (tool: VectorEditTool) => void;
  setSel: (sel: number[]) => void;
}>((set) => ({
  tool: "move",
  sel: [],
  setTool: (tool) => set({ tool }),
  setSel: (sel) => set({ sel }),
}));
