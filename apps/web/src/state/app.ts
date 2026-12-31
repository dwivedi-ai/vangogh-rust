import { create } from "zustand";
import { setBigNudge } from "@vangogh/ui";
import { persist } from "zustand/middleware";
import type { LensSource } from "../api/types";
import { updateRuntime, type RuntimePreferences, type ModelPreference } from "./runtime";
export * from "./runtime";

export type FileView = "grid" | "list";
export type FileSort = "lastViewed" | "lastModified" | "name";
export type FileFilter = "all" | "starred" | "withScreens";
/** Suggest = AI changes wait for review; Apply = they land when the run ends (still one undo). */
export type AiMode = "suggest" | "apply";
/** Settings → Appearance. */
export type Density = "comfortable" | "compact";
export type Theme = "dark" | "light" | "dark-high-contrast";

interface AppState extends RuntimePreferences {
  fileView: FileView;
  /** The Assets panel's view (Figma: Grid / List). */
  assetView: FileView;
  fileSort: FileSort;
  fileFilter: FileFilter;
  commandOpen: boolean;
  setProvider: (provider: string, key?: string) => void;
  setModel: (provider: string, preference: ModelPreference, key?: string) => void;
  pinProvider: (provider: string, key: string, session: string, sent?: ModelPreference) => void;
  /** The mode the person picked; null until they pick one (runs then get Suggest, or their skill's own default). */
  aiMode: AiMode | null;
  density: Density;
  theme: Theme;
  /** Settings → Toolbar: the editor's toolbar set, and the user's custom sets (JSON text). */
  toolbarSet: string;
  customToolbars: string[];
  /** Settings → Keyboard: how far the arrow keys move layers (px), and with ⇧ (Figma's nudge amounts). */
  nudge: { small: number; big: number };
  /** Preferences (Figma's): stay on a creation tool after drawing; outline layers under the pointer. */
  keepToolSelected: boolean;
  highlightOnHover: boolean;
  newProjectOpen: boolean;
  openFolderOpen: boolean;
  /** "Open a codebase…", optionally preset to a source (it then reads it at once). */
  codebase: { open: boolean; source?: LensSource };
  /** Import dialog (`.vangogh` files), optionally preset to a project. */
  importFile: { open: boolean; projectId?: string };
  newFile: { open: boolean; projectId?: string };
  setFileView: (v: FileView) => void;
  setAssetView: (v: FileView) => void;
  setFileSort: (v: FileSort) => void;
  setFileFilter: (v: FileFilter) => void;
  setCommandOpen: (open: boolean) => void;
  setAiMode: (mode: AiMode) => void;
  setDensity: (d: Density) => void;
  setTheme: (theme: Theme) => void;
  setToolbarSet: (id: string) => void;
  setCustomToolbars: (sets: string[]) => void;
  setNudge: (nudge: Partial<{ small: number; big: number }>) => void;
  setKeepToolSelected: (on: boolean) => void;
  setHighlightOnHover: (on: boolean) => void;
  setNewProjectOpen: (open: boolean) => void;
  setOpenFolderOpen: (open: boolean) => void;
  openCodebase: (source?: LensSource) => void;
  closeCodebase: () => void;
  openImport: (projectId?: string) => void;
  closeImport: () => void;
  openNewFile: (projectId?: string) => void;
  closeNewFile: () => void;
}

export const useApp = create<AppState>()(
  persist(
    (set) => ({
      fileView: "grid",
      assetView: "grid",
      fileSort: "lastViewed",
      fileFilter: "all",
      commandOpen: false,
      aiModel: "default",
      defaultProvider: null,
      sessionProviders: {},
      providerModels: {},
      providerEfforts: {},
      sessionModels: {},
      aiMode: null,
      density: "comfortable",
      theme: "dark",
      toolbarSet: "quick-edit",
      customToolbars: [],
      nudge: { small: 1, big: 10 },
      keepToolSelected: false,
      highlightOnHover: true,
      newProjectOpen: false,
      openFolderOpen: false,
      codebase: { open: false },
      importFile: { open: false },
      newFile: { open: false },
      setFileView: (fileView) => set({ fileView }),
      setAssetView: (assetView) => set({ assetView }),
      setFileSort: (fileSort) => set({ fileSort }),
      setFileFilter: (fileFilter) => set({ fileFilter }),
      setCommandOpen: (commandOpen) => set({ commandOpen }),
      setProvider: (provider, key) => set((s) => key
        ? updateRuntime(s, key, provider)
        : { defaultProvider: provider }),
      setModel: (provider, preference, key) => set((s) => key
        ? updateRuntime(s, key, provider, preference)
        : {
            providerModels: { ...s.providerModels, [provider]: preference.model },
            providerEfforts: { ...s.providerEfforts, [provider]: preference.effort },
          }),
      pinProvider: (provider, key, session, sent) => set((s) => {
        // Move a new thread's choices to its assigned ID. A switch made while
        // waiting for the acknowledgement always belongs to the NEXT request.
        const current = s.sessionProviders[key] ?? provider;
        const preferences = { ...s.sessionModels[key] };
        if (sent) preferences[provider] ??= { model: sent.model, effort: sent.effort };
        const next = updateRuntime(s, session, current);
        next.sessionModels[session] = preferences;
        if (key !== session) {
          delete next.sessionProviders[key];
          delete next.sessionModels[key];
        }
        return next;
      }),
      setAiMode: (aiMode) => set({ aiMode }),
      setDensity: (density) => set({ density }),
      setTheme: (theme) => set({ theme }),
      setToolbarSet: (toolbarSet) => set({ toolbarSet }),
      setCustomToolbars: (customToolbars) => set({ customToolbars }),
      setNudge: (n) => set((s) => ({ nudge: { ...s.nudge, ...n } })),
      setKeepToolSelected: (keepToolSelected) => set({ keepToolSelected }),
      setHighlightOnHover: (highlightOnHover) => set({ highlightOnHover }),
      setNewProjectOpen: (newProjectOpen) => set({ newProjectOpen }),
      setOpenFolderOpen: (openFolderOpen) => set({ openFolderOpen }),
      openCodebase: (source) => set({ codebase: { open: true, source } }),
      closeCodebase: () => set({ codebase: { open: false } }),
      openImport: (projectId) => set({ importFile: { open: true, projectId } }),
      closeImport: () => set({ importFile: { open: false } }),
      openNewFile: (projectId) => set({ newFile: { open: true, projectId } }),
      closeNewFile: () => set({ newFile: { open: false } }),
    }),
    {
      name: "vangogh.app",
      merge(saved, current) {
        const prefs = saved as Partial<AppState> & { contrast?: string } | undefined;
        const theme = prefs?.theme ?? (prefs?.contrast === "high" ? "dark-high-contrast" : current.theme);
        return { ...current, ...prefs, theme };
      },
      partialize: (s) => ({ fileView: s.fileView, assetView: s.assetView, fileSort: s.fileSort, fileFilter: s.fileFilter, aiModel: s.aiModel, defaultProvider: s.defaultProvider, sessionProviders: s.sessionProviders, providerModels: s.providerModels, providerEfforts: s.providerEfforts, sessionModels: s.sessionModels, aiMode: s.aiMode, density: s.density, theme: s.theme, toolbarSet: s.toolbarSet, customToolbars: s.customToolbars, nudge: s.nudge, keepToolSelected: s.keepToolSelected, highlightOnHover: s.highlightOnHover }),
    },
  ),
);

// Number fields' ⇧↑/↓ use the big nudge too (packages/ui keeps no app state).
setBigNudge(useApp.getState().nudge.big);
useApp.subscribe((s) => setBigNudge(s.nudge.big));
