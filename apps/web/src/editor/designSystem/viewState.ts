import type { NodeId } from "@vangogh/engine";
import { create } from "zustand";

/*
 * The Local variables view (Figma 2026: the Variables button in the left navigation opens it
 * full-window; Minimize makes it a floating, resizable window over the canvas; Expand restores).
 */

interface VariablesViewState {
  open: boolean;
  /** Floating window instead of full-window. */
  minimized: boolean;
  /** The collection shown (null: the file's first). */
  collection: NodeId | null;
  /** The group filter in the sidebar ("" = all of the collection's variables). */
  group: string;
  sidebar: boolean;
  /** A variable just created: its row opens with the name in edit mode (Figma). */
  renameNext: NodeId | null;
  setRenameNext: (id: NodeId | null) => void;
  show: (collection?: NodeId | null) => void;
  close: () => void;
  toggle: () => void;
  setMinimized: (minimized: boolean) => void;
  setCollection: (collection: NodeId | null) => void;
  setGroup: (group: string) => void;
  toggleSidebar: () => void;
}

export const useVariablesView = create<VariablesViewState>((set, get) => ({
  open: false,
  minimized: false,
  collection: null,
  group: "",
  sidebar: true,
  renameNext: null,
  setRenameNext: (renameNext) => set({ renameNext }),
  show: (collection) => set({ open: true, ...(collection !== undefined ? { collection, group: "" } : {}) }),
  close: () => set({ open: false }),
  toggle: () => (get().open ? set({ open: false }) : set({ open: true })),
  setMinimized: (minimized) => set({ minimized }),
  setCollection: (collection) => set({ collection, group: "" }),
  setGroup: (group) => set({ group }),
  toggleSidebar: () => set((s) => ({ sidebar: !s.sidebar })),
}));
