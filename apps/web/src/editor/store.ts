import { maxWidthQuery, editorMetrics } from "@vangogh/ui";
import { create } from "zustand";
import { createJSONStorage, persist, type PersistStorage } from "zustand/middleware";
import { shallow } from "zustand/shallow";
import type { NodeId } from "@vangogh/engine";
import type { ToolId } from "../toolbar/tools";
import { TOOLS } from "../toolbar/tools";
import type { CodeTarget } from "../api/types";
import { ancestorsOf } from "./doc/selection";
import { shownDoc } from "./doc/scene";
import type { CommentAnchor } from "../api/types";
import { draftKey, type ContextChip } from "./ai/chips";

const LEFT_SECTIONS = ["layers", "components", "skills"] as const;
type LeftSection = (typeof LEFT_SECTIONS)[number];
export type RightTab = "design" | "ai" | "inspect";
/** What the Design check looks at. */
export type CheckScope = "page" | "selection" | "file";
/** Canvas view while reviewing an AI suggestion. */
export type ReviewView = "after" | "before";

const { min, max, layers, inspector } = editorMetrics;
const clampPanel = (width: number) => Math.round(Math.min(max, Math.max(min, width)));
/** Figma's zoom range: 1% – 25600%. */
export const ZOOM_MIN = 0.01;
export const ZOOM_MAX = 256;

interface Viewport {
  zoom: number;
  panX: number;
  panY: number;
}

interface EditorState {
  /* chrome */
  tool: ToolId;
  dropdownChoice: Record<string, ToolId>;
  leftSection: LeftSection;
  leftWidth: number;
  rightWidth: number;
  setRightWidth: (width: number) => void;
  drawer: "left" | "right" | null;
  leftCollapsed: boolean;
  /** ⌘\\ (Figma's Show/hide UI): only the canvas shows. Not persisted. */
  uiHidden: boolean;
  rightTab: RightTab;
  /** Language of Inspect ▸ Code (remembered, like Figma's Dev Mode). */
  codeTarget: CodeTarget;
  quickPromptOpen: boolean;
  /** Size of the last top-level frame the Frame tool made: the next click uses it (Figma). */
  lastFrameSize: { w: number; h: number } | null;

  /* viewport */
  viewport: Viewport;

  /* view of the synced document (the document itself lives in the sync session) */
  pageId: NodeId | null;
  selection: NodeId[];
  hover: NodeId | null;
  /** Where the hover comes from: a Layers row highlights its layer even with Highlight layers on hover off. */
  hoverFromLayers: boolean;
  expanded: Record<NodeId, boolean>;
  popoverFor: NodeId | null;
  /** Page point the element popover opens at (where the element was clicked). */
  popoverAt: { x: number; y: number } | null;
  /** Text layer being edited in place. */
  editingText: NodeId | null;
  /** It is a new text layer the Text tool just created (its editor is NewTextEditor). */
  editingTextNew: boolean;
  /** Where the press that started the edit was (client px): the caret goes there (UF1.12). */
  editingTextCaret: { x: number; y: number } | null;
  /** Vector layer in vector edit mode (vertices and handles on canvas; Enter / double-click). */
  editingVector: NodeId | null;

  /* AI sessions (stored per project on the server; see SessionsSection and fileSession.ts) */
  projectId: string | null;
  /** The open file (sessions are organized per file, S4.3). */
  fileId: string | null;
  /** Applied design checks in this open file. Never part of saved preferences. */
  appliedFixes?: ReadonlySet<string>;
  /** The session new prompts go to, the one the Sessions header names (null = the next prompt starts a new one). */
  activeSessionId: string | null;
  /**
   * The session the person picked per file, so returning to the file reopens it; without one, a
   * file opens on its last session from the run history (journey 2A) or a fresh draft (1A).
   */
  sessionByFile: Record<string, string>;
  /**
   * The open file's session is settled: adopted from its run history once, or chosen by the person
   * (a pick, a new session, Continue in new session). Session lists that change later never switch it.
   */
  sessionSettled: boolean;
  /** Session view (true) or session list (false) in the Sessions section. */
  sessionOpen: boolean;
  /**
   * The "continue a session" list above the composer (journey 3A): shown when a file opens, until
   * the first send or a pick; then it collapses to "Switch session ▾" in the header.
   */
  continueList: boolean;
  draftChips: ContextChip[];
  /** Unsent references from other projects in this tab. */
  parkedChips: ContextChip[];
  /** Run whose suggestion is shown on the canvas (null = the latest one with changes). */
  reviewRunId: string | null;
  /** The right panel shows the file's suggestions (Review list) instead of properties. */
  reviewPanel: boolean;
  /** The Design check panel (lint) replaces the properties panel; its scope is remembered. */
  checkPanel: boolean;
  /** Version history (S4.4c) replaces the properties panel, as in Figma. */
  versionsPanel: boolean;
  checkScope: CheckScope;
  reviewView: ReviewView;
  /** Layers highlighted from the session view (hovering a step or chip). */
  aiHighlight: NodeId[];

  /** Alt is held: show distance redlines from the selection (P1.3.3). */
  measuring: boolean;
  /** View ▸ Outline mode (⌘Y): every layer drawn as a thin outline (P3.8). */
  outlineMode: boolean;

  /* comments (Comment tool, C) */
  /** Thread whose popover is open. */
  openThread: string | null;
  /** A new comment being written at this anchor. */
  draftPin: CommentAnchor | null;
  showResolved: boolean;
  /** Export settings per layer (kept for the session; stored on layers in a later schema). */

  setTool: (t: ToolId, fromGroup?: string) => void;
  setLeftSection: (s: LeftSection) => void;
  setLeftWidth: (w: number) => void;
  toggleLeft: () => void;
  toggleUi: () => void;
  setRightTab: (t: RightTab) => void;
  setCodeTarget: (t: CodeTarget) => void;
  setQuickPrompt: (open: boolean) => void;
  setLastFrameSize: (size: { w: number; h: number }) => void;

  setViewport: (v: Partial<Viewport>) => void;

  setPage: (id: NodeId | null) => void;
  /** Replace the selection; reveals the selected layers in the layer tree. */
  select: (ids: NodeId | readonly NodeId[] | null) => void;
  setHover: (id: NodeId | null, fromLayers?: boolean) => void;
  openPopover: (id: NodeId | null, at?: { x: number; y: number }) => void;
  /** Edit a text layer in place; `caretAt` (a client point) puts the caret there instead of selecting all. */
  setEditingText: (id: NodeId | null, isNew?: boolean, caretAt?: { x: number; y: number } | null) => void;
  setEditingVector: (id: NodeId | null) => void;
  toggleExpanded: (id: NodeId, open?: boolean) => void;
  /** Open or close several layers' rows at once (⌥-click a chevron, Collapse layers). */
  setExpanded: (ids: readonly NodeId[], open: boolean) => void;
  /** Collapse every row except the path to the selection (Figma's Collapse layers, ⌥L). */
  collapseLayers: () => void;

  /** The editor opened `fileId` of `projectId` (from the file's metadata). */
  setFile: (projectId: string, fileId: string) => void;
  /** Open a session's view, the person's pick for this file (null = back to the list; the active session stays). */
  openSession: (id: string | null) => void;
  /** Make `id` the session new prompts go to (null = next prompt starts a new session). */
  setActiveSession: (id: string | null) => void;
  /** The file's last session from its run history, once per file open and unless the person already chose (journey 2A). */
  adoptSession: (fileId: string, id: string | null) => void;
  addChip: (chip: Omit<ContextChip, "id">) => void;
  removeChip: (id: string) => void;
  clearChips: () => void;
  setReviewRun: (runId: string | null) => void;
  setReviewPanel: (open: boolean) => void;
  setCheckPanel: (open: boolean) => void;
  setVersionsPanel: (open: boolean) => void;
  setCheckScope: (scope: CheckScope) => void;
  setReviewView: (view: ReviewView) => void;
  setAiHighlight: (ids: readonly NodeId[]) => void;
  setMeasuring: (on: boolean) => void;
  toggleOutlineMode: () => void;
  setOpenThread: (id: string | null) => void;
  setDraftPin: (anchor: CommentAnchor | null) => void;
  setShowResolved: (show: boolean) => void;
}

let seq = 100;
const uid = (p: string) => `${p}-${++seq}`;

const NO_IDS: NodeId[] = [];

/** Attachments stay owned by their file and thread, including across a late restore. */
export function partitionChips(projectId: string | null, chips: ContextChip[]) {
  const here = (chip: ContextChip) => chip.owner && JSON.parse(chip.owner)[0] === projectId;
  return { draftChips: chips.filter(here), parkedChips: chips.filter(c => !here(c)) };
}

const preferences = (s: EditorState) => ({
  leftWidth: s.leftWidth,
  rightWidth: s.rightWidth,
  leftCollapsed: s.leftCollapsed,
  leftSection: s.leftSection,
  rightTab: s.rightTab,
  codeTarget: s.codeTarget,
  checkScope: s.checkScope,
  sessionByFile: s.sessionByFile,
});

type Preferences = ReturnType<typeof preferences>;
const storage = createJSONStorage<Preferences>(() => localStorage);
let savedPreferences: Preferences | undefined;

// Viewport, hover and drag updates go through this store several times per frame.
const preferenceStorage: PersistStorage<Preferences> = {
  getItem: (key) => storage?.getItem(key) ?? null,
  setItem(key, value) {
    if (savedPreferences && shallow(savedPreferences, value.state)) return;
    storage?.setItem(key, value);
    savedPreferences = value.state;
  },
  removeItem(key) {
    savedPreferences = undefined;
    storage?.removeItem(key);
  },
};

function toolState(s: EditorState, tool: ToolId, fromGroup?: string): Partial<EditorState> {
  return {
    tool,
    drawer: tool === "comment" || tool === "frame" ? "right" : null,
    popoverFor: tool === "select-elements" ? s.popoverFor : null,
    editingText: null,
    editingTextNew: false,
    // Vector edit mode keeps the Move and Pen tools (Figma's edit-mode toolbar).
    editingVector: tool === "move" || tool === "pen" ? s.editingVector : null,
    // Comment pins and threads live in the Comment tool.
    openThread: tool === "comment" ? s.openThread : null,
    draftPin: tool === "comment" ? s.draftPin : null,
    dropdownChoice: fromGroup ? { ...s.dropdownChoice, [fromGroup]: tool } : s.dropdownChoice,
  };
}

// Frame presets and comments replace the inspector. Explicit navigation must
// leave those tools, including from keyboard shortcuts and deep links.
function showInspector(s: EditorState): Partial<EditorState> {
  return {
    ...(s.tool === "frame" || s.tool === "comment" ? toolState(s, "move") : {}),
    drawer: "right", reviewPanel: false, versionsPanel: false, checkPanel: false,
  };
}

export const useEditor = create<EditorState>()(
  persist(
    (set, get) => ({
      tool: "move",
      dropdownChoice: {},
      leftSection: "layers",
      leftWidth: layers,
      rightWidth: inspector,
      drawer: null,
      leftCollapsed: false,
      uiHidden: false,
      rightTab: "design",
      codeTarget: "react",
      quickPromptOpen: false,
      lastFrameSize: null,
      viewport: { zoom: 0.5, panX: 80, panY: 80 },
      pageId: null,
      selection: [],
      hover: null,
      hoverFromLayers: false,
      expanded: {},
      popoverFor: null,
      popoverAt: null,
      editingText: null,
      editingTextNew: false,
      editingTextCaret: null,
      editingVector: null,
      projectId: null,
      fileId: null,
      activeSessionId: null,
      sessionByFile: {},
      sessionSettled: false,
      sessionOpen: false,
      continueList: true,
      draftChips: [],
      parkedChips: [],
      reviewRunId: null,
      reviewPanel: false,
      checkPanel: false,
      versionsPanel: false,
      checkScope: "page",
      reviewView: "after",
      aiHighlight: NO_IDS,
      openThread: null,
      measuring: false,
      outlineMode: false,
      draftPin: null,
      showResolved: false,

      setTool: (tool, fromGroup) => {
        if (TOOLS[tool].kind === "action") return;
        set((s) => toolState(s, tool, fromGroup));
      },
      setLeftSection: (leftSection) => set({ leftSection, leftCollapsed: false, drawer: "left" }),
      setLeftWidth: (w) => set({ leftWidth: clampPanel(w) }),
      setRightWidth: (w) => set({ rightWidth: Math.max(inspector, clampPanel(w)) }),
      toggleLeft: () => set(s => maxWidthQuery(editorMetrics.narrow).matches
        ? { leftCollapsed: false, drawer: s.drawer === "left" ? null : "left" }
        : { leftCollapsed: !s.leftCollapsed, drawer: null }),
      toggleUi: () => set((s) => ({ uiHidden: !s.uiHidden })),
      setRightTab: (rightTab) => set(s => ({ ...showInspector(s), rightTab })),
      setCodeTarget: (codeTarget) => set({ codeTarget }),
      setQuickPrompt: (quickPromptOpen) => set({ quickPromptOpen }),
      setLastFrameSize: (lastFrameSize) => set({ lastFrameSize }),

      setViewport: (v) =>
        set((s) => ({
          viewport: {
            zoom: Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, v.zoom ?? s.viewport.zoom)),
            panX: v.panX ?? s.viewport.panX,
            panY: v.panY ?? s.viewport.panY,
          },
        })),

      setPage: (pageId) => set((s) => (s.pageId === pageId ? s : { pageId, selection: [], hover: null, popoverFor: null, editingText: null, editingTextNew: false, editingVector: null })),
      select: (ids) => {
        const prev = get();
        const selection = ids === null ? [] : typeof ids === "string" ? [ids] : [...ids];
        // Layers opens the way to each selected layer as it lists them: as the canvas shows them.
        const doc = shownDoc();
        let expanded = prev.expanded;
        if (doc) {
          for (const id of selection) {
            for (const a of ancestorsOf(doc, id)) {
              if (!expanded[a]) expanded = { ...expanded, [a]: true };
            }
          }
        }
        const same = selection.length === prev.selection.length && selection.every((id, i) => id === prev.selection[i]);
        set({
          selection: same ? prev.selection : selection,
          expanded,
          popoverFor: selection.length ? prev.popoverFor : null,
          editingText: same ? prev.editingText : null,
          editingTextNew: same ? prev.editingTextNew : false,
          editingVector: prev.editingVector && selection.length === 1 && selection[0] === prev.editingVector ? prev.editingVector : null,
        });
      },
      setHover: (hover, fromLayers = false) => set((s) => (s.hover === hover && s.hoverFromLayers === fromLayers ? s : { hover, hoverFromLayers: fromLayers })),
      openPopover: (popoverFor, at) => set({ popoverFor, popoverAt: popoverFor ? (at ?? null) : null }),
      setEditingText: (editingText, isNew = false, caretAt = null) => set({ editingText, editingTextNew: !!editingText && isNew, editingTextCaret: editingText ? caretAt : null }),
      setEditingVector: (editingVector) =>
        set((s) => ({ editingVector, selection: editingVector && !(s.selection.length === 1 && s.selection[0] === editingVector) ? [editingVector] : s.selection, editingText: null, editingTextNew: false })),
      toggleExpanded: (id, open) => set((s) => ({ expanded: { ...s.expanded, [id]: open ?? !s.expanded[id] } })),
      setExpanded: (ids, open) =>
        set((s) => {
          const expanded = { ...s.expanded };
          for (const id of ids) {
            if (open) expanded[id] = true;
            else delete expanded[id];
          }
          return { expanded };
        }),
      collapseLayers: () =>
        set((s) => {
          const doc = shownDoc();
          const expanded: Record<NodeId, boolean> = {};
          if (doc) for (const id of s.selection) for (const a of ancestorsOf(doc, id)) expanded[a] = true;
          return { expanded };
        }),

      setFile: (projectId, fileId) =>
        set((s) => {
          if (s.projectId === projectId && s.fileId === fileId) return s;
          // While the editor's first file is still loading its project (a slow `GET
          // /api/files/:id`), a run may already have opened its session: it belongs to this
          // file, so keep it (and its review) rather than closing it (e2e:safety flake).
          if (s.projectId === null && s.activeSessionId) {
            return { projectId, fileId, sessionByFile: { ...s.sessionByFile, [fileId]: s.activeSessionId }, sessionSettled: true };
          }
          return {
            projectId,
            fileId,
            appliedFixes: undefined,
            activeSessionId: s.sessionByFile[fileId] ?? null,
            sessionSettled: false,
            sessionOpen: true,
            continueList: true,
            ...partitionChips(projectId, [...s.draftChips, ...s.parkedChips]),
            reviewRunId: null,
            reviewView: "after" as const,
          };
        }),
      openSession: (id) =>
        set((s) => {
          if (id === null) return { sessionOpen: false };
          const sessionByFile = s.fileId ? { ...s.sessionByFile, [s.fileId]: id } : s.sessionByFile;
          return { ...showInspector(s), activeSessionId: id, sessionByFile, sessionSettled: true, sessionOpen: true, continueList: false, rightTab: "ai" };
        }),
      setActiveSession: (id) =>
        set((s) => {
          if (!s.fileId) return { activeSessionId: id, sessionSettled: true };
          const sessionByFile = { ...s.sessionByFile };
          if (id) sessionByFile[s.fileId] = id;
          else delete sessionByFile[s.fileId];
          return { activeSessionId: id, sessionByFile, sessionSettled: true };
        }),
      adoptSession: (fileId, id) =>
        set((s) => {
          if (s.fileId !== fileId || s.sessionSettled) return s;
          return s.sessionByFile[fileId] ? { sessionSettled: true } : { activeSessionId: id, sessionSettled: true };
        }),
      addChip: (chip) =>
        set((s) => {
          const owner = draftKey(s.projectId, s.fileId, s.activeSessionId);
          if (s.draftChips.some((c) => c.owner === owner && c.kind === chip.kind && c.label === chip.label && c.nodeId === chip.nodeId)) return s;
          return { sessionSettled: true, draftChips: [...s.draftChips, { ...chip, owner, id: uid("chip") }] };
        }),
      removeChip: (id) => set((s) => ({ draftChips: s.draftChips.filter((c) => c.id !== id), parkedChips: s.parkedChips.filter(c => c.id !== id) })),
      clearChips: () => set({ draftChips: [], parkedChips: [] }),
      setReviewRun: (reviewRunId) => set({ reviewRunId, reviewView: "after" }),
      setReviewPanel: (reviewPanel) => set(s => reviewPanel ? { ...showInspector(s), reviewPanel } : { reviewPanel }),
      setCheckPanel: (checkPanel) => set(s => checkPanel ? { ...showInspector(s), checkPanel } : { checkPanel }),
      setVersionsPanel: (versionsPanel) => set(s => versionsPanel ? { ...showInspector(s), versionsPanel } : { versionsPanel }),
      setCheckScope: (checkScope) => set({ checkScope }),
      setReviewView: (reviewView) => set({ reviewView }),
      setMeasuring: (measuring) => set((s) => (s.measuring === measuring ? s : { measuring })),
      toggleOutlineMode: () => set((s) => ({ outlineMode: !s.outlineMode })),
      setOpenThread: (openThread) => set({ openThread, draftPin: null }),
      setDraftPin: (draftPin) => set({ draftPin, openThread: null }),
      setShowResolved: (showResolved) => set({ showResolved }),
      setAiHighlight: (ids) => set((s) => (ids.length === 0 && s.aiHighlight.length === 0 ? s : { aiHighlight: ids.length ? [...ids] : NO_IDS })),
    }),
    {
      name: "vangogh.editor",
      version: 1,
      partialize: preferences,
      storage: preferenceStorage,
      // Old preferences placed conversations on the left and had a prototype placeholder.
      merge: (saved, current) => {
        const s = { ...current, ...(saved as Partial<EditorState>) };
        if (!LEFT_SECTIONS.includes(s.leftSection)) {
          if (String(s.leftSection) === "sessions" && !s.leftCollapsed) s.rightTab = "ai";
          s.leftSection = "layers";
        }
        if (s.rightTab !== "ai" && s.rightTab !== "inspect") s.rightTab = "design";
        return s;
      },
    },
  ),
);
