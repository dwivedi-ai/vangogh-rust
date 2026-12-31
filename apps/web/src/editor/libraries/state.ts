import { create } from "zustand";

/*
 * The Libraries modal (⌥3; Figma § 11): open on a tab, and what it shows there — the publish
 * form of this file, a library's items, an update under review. One per editor.
 */

export type LibrariesTab = "libraries" | "updates" | "research";

/** What the modal's tab shows beyond its list. */
type LibrariesView =
  | { kind: "list" }
  | { kind: "publish" }
  | { kind: "library"; file: string }
  /** Swap library: from `file` to `to` (none yet: choose one). */
  | { kind: "swap"; file: string; to?: string }
  | { kind: "review"; file: string; key: string }
  | { kind: "note"; id: string };

interface LibrariesModal {
  open: boolean;
  tab: LibrariesTab;
  view: LibrariesView;
  /** The version this file just published (a quiet line in This file), until the modal closes. */
  published: number | null;
  /** Open on `tab` (default: the one last shown), showing `view` (default: its list). */
  show(tab?: LibrariesTab, view?: LibrariesView): void;
  hide(): void;
  setTab(tab: LibrariesTab): void;
  setView(view: LibrariesView): void;
  setPublished(version: number): void;
}

const LIST: LibrariesView = { kind: "list" };

export const useLibrariesModal = create<LibrariesModal>((set, get) => ({
  open: false,
  tab: "libraries",
  view: LIST,
  published: null,
  show: (tab, view) => set({ open: true, tab: tab ?? get().tab, view: view ?? LIST }),
  hide: () => set({ open: false, view: LIST, published: null }),
  setTab: (tab) => set({ tab, view: LIST }),
  setView: (view) => set({ view }),
  setPublished: (version) => set({ published: version, view: LIST }),
}));
