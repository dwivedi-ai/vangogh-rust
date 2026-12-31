import { LibrariesModal } from "./libraries/LibrariesModal";
import { useLibrariesModal } from "./libraries/state";
import { useLibraryWatcher } from "./libraries/status";
import type { NodeId } from "@vangogh/engine";
import { frameLike } from "./doc/kinds";
import { useNavigate, useParams, useSearch } from "../navigation";
import { setImageFile } from "./paint/images";
import { maxWidthQuery, editorMetrics, Button, EmptyState, toast } from "@vangogh/ui";
import { useQueryClient } from "@tanstack/react-query";
import { IconHome, IconMissingFile, IconReset, IconReview, IconTrash } from "@vangogh/ui/icons";
import { useEffect, useLayoutEffect, useMemo, useState } from "react";
import { api } from "../api";
import { errorMessage, useFile, useProjects, useWorkspaceAccess } from "../api/queries";
import { toggleDesignCheck } from "./checks/DesignCheckPanel";
import { CommandPalette, type PaletteItem } from "../components/CommandPalette";
import { isTyping, onCanvasContext, repeating, useHotkeys } from "../lib/hotkeys";
import { CHORDS } from "../lib/shortcuts";
import { useRenderSettings } from "./canvas/renderSettings";
import { useView } from "./viewState";
import { useApp } from "../state/app";
import { DEFAULT_TOOLBAR_SET, getToolbarSet, toolsInSet } from "../toolbar/toolbar";
import { Toolbar, focusToolbar, useToolAction } from "../toolbar/Toolbar";
import { TOOLS } from "../toolbar/tools";
import { CanvasViewport } from "./canvas/CanvasViewport";
import { fitAll, fitSelection, zoomAt, zoomStep } from "./canvas/viewport";
import { LeftPanel } from "./shell/LeftPanel";
import { installRelayout } from "./doc/relayout";
import { ErrorBoundary } from "../components/ErrorBoundary";
import { EditorCenter, StudioLayout } from "./shell/StudioLayout";
import { CanvasFooter } from "./shell/CanvasFooter";
import { RuntimeHistory } from "../components/ModelSelect";
import { NativeRequests } from "./ai/NativeRequests";
import { QuickPrompt } from "./ai/QuickPrompt";
import { startNewSession, useRunStatusSync } from "./ai/runs";
import { useFileSession } from "./ai/fileSession";
import { bindDraftRecovery } from "./ai/draftRecovery";
import { useFocusScreen, useRevertParam, useSessionLink, useVersionParam } from "./deepLinks";
import { useCommentsSync } from "./comments/threads";
import { useLensSync } from "./lens/sync";
import { useFontSync } from "./canvas/fonts";
import { useTextSession } from "./canvas/textSession";
import { BatchRenameDialog, renameSelection } from "./layers/BatchRenameDialog";
import { FindReplace } from "./text/FindBar";
import { ExportDialog, useExportDialog } from "./export/ExportDialog";
import { useFind } from "./text/findReplace";
import { copyAsPng, copyProperties, installClipboard, pasteProperties, pasteSpecial } from "./clipboard/transfer";
import { RightPanel } from "./shell/RightPanel";
import { VariablesView } from "./designSystem/VariablesView";
import { convertToSlot, createComponent, detachInstances, goToMain } from "./designSystem/componentActions";
import { useEditor } from "./store";
import { TopBar } from "./shell/TopBar";
import { ShortcutsPanel, useShortcutsPanel } from "./shell/ShortcutsPanel";
import { asSystem, installSelectionSteps } from "./doc/selectionSteps";
import {
  alignSelection, booleanSelection, deleteSelection, duplicateSelection, enterSelection, flattenSelection, maskSelection, outlineStrokeSelection, groupSelection, nudgeSelection, redo, reorderSelection, selectAll, selectParent,
  undo, ungroupSelection, frameSelection, addAutoLayoutSelection, removeAutoLayoutSelection, selectSibling, wrapInSection, distributeSelection, tidySelection, flipSelection, toggleLockedSelection, toggleVisibleSelection,
  opacityKey, removePaintsSelection, selectedIds, selectInverse, selectMatching, swapFillStrokeSelection, toggleUiVisibility,
} from "./doc/actions";
import { ALIGN_KEYS } from "./doc/commands";
import { usePreview } from "./doc/preview";
import { activeSession, docSnapshot, useDoc, useFileSync } from "./doc/useFileSync";
import { VersionDialogs } from "./versions/VersionsPanel";
import { rememberedPage, rememberPage } from "./canvas/viewMemory";
import { exitPreview, isPreviewing, openVersionDialog, useVersionsSync } from "./versions/history";

/** Keep the editor's view state valid as the document changes (resyncs, undo, AI edits). */
function useReconcileView(fileId: string) {
  const session = useFileSync(fileId);
  useEffect(() => {
    // A different file starts with a clean view.
    useEditor.setState({ pageId: null, selection: [], hover: null, popoverFor: null, editingText: null, editingTextNew: false, expanded: {} });
    usePreview.getState().clear();
    const reconcile = () => {
      const doc = docSnapshot().doc;
      if (!doc) return;
      const s = useEditor.getState();
      const pages = doc.pages();
      if (!s.pageId || !doc.get(s.pageId)) {
        // Reopen on the page the person last had open here (`viewMemory`), else the first.
        const last = rememberedPage(fileId);
        s.setPage(last && pages.includes(last) ? last : (pages[0] ?? null));
      }
      const shown = useEditor.getState().pageId;
      if (shown) rememberPage(fileId, shown);
      const exists = (id: string | null) => !id || !!doc.get(id);
      const selection = s.selection.filter((id) => doc.get(id));
      // Layers that went away leave the selection: not an undo step.
      if (selection.length !== s.selection.length) asSystem(() => useEditor.setState({ selection }));
      if (!exists(s.hover)) s.setHover(null);
      if (!exists(s.popoverFor)) s.openPopover(null);
      if (!exists(s.editingText)) s.setEditingText(null);
    };
    reconcile();
    const off = session.subscribe(reconcile);
    return () => {
      off();
    };
  }, [session, fileId]);
  return session;
}

/**
 * N / ⇧N (Figma): select the next / previous top-level frame on the page, in layer order, and zoom
 * to it — from the frame the selection is in (or the first / last one).
 */
function stepFrame(dir: 1 | -1): void {
  const doc = docSnapshot().doc;
  const { pageId, selection, select } = useEditor.getState();
  if (!doc || !pageId) return;
  const frames = doc.children(pageId).filter((id) => frameLike(doc.get(id)) && doc.get(id)!.visible);
  if (!frames.length) return;
  const top = (id: NodeId | undefined) => {
    let cur = id;
    while (cur && doc.get(cur)?.parent !== pageId) cur = doc.get(cur)?.parent ?? undefined;
    return cur;
  };
  const i = frames.indexOf(top(selection[0]) ?? "");
  const next = frames[i < 0 ? (dir > 0 ? 0 : frames.length - 1) : (i + dir + frames.length) % frames.length]!;
  select([next]);
  requestAnimationFrame(() => fitSelection());
}

/** The default set's tools keep their keys whatever toolbar is shown (V, R, T… always work). */
const CORE_TOOLS = toolsInSet(getToolbarSet(DEFAULT_TOOLBAR_SET));

/** The open file was moved to the trash (here or elsewhere): the server ended its session. */
function TrashedFile({ fileId, name }: { fileId: string; name: string | undefined }) {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const [restoring, setRestoring] = useState(false);
  const restore = async () => {
    const session = activeSession();
    setRestoring(true);
    try {
      await api.restoreFile(fileId);
      void qc.invalidateQueries();
      if (session?.fileId === fileId && session === activeSession()) session.restart();
    } catch (err) {
      toast({ tone: "danger", title: "Couldn't restore", description: errorMessage(err) });
    } finally {
      setRestoring(false);
    }
  };
  return (
    <div className="editor-missing">
      <EmptyState
        icon={<IconTrash />}
        title="This file was moved to Trash"
        description={`${name ? `“${name}”` : "It"} can't be edited while it's in the trash. Restore it to keep working.`}
        action={
          <>
            <Button variant="primary" icon={<IconReset />} loading={restoring} onClick={() => void restore()}>
              Restore
            </Button>
            <Button icon={<IconHome />} onClick={() => void navigate({ to: "/" })}>
              Back to files
            </Button>
          </>
        }
      />
    </div>
  );
}

export function EditorPage() {
  const fileId = useParams("fileId");
  // Image paints load from this file's project (idempotent, so it's safe during render: the
  // canvas renders images on its first paint).
  setImageFile(fileId);
  const file = useFile(fileId);
  const session = useReconcileView(fileId);
  const { data: access } = useWorkspaceAccess();
  useLayoutEffect(() => {
    if (access?.root) bindDraftRecovery(access.root);
  }, [access?.root]);
  const projectPath = useProjects().data?.find((p) => p.id === file.data?.projectId)?.path;
  const writeIssue = access?.rootDisconnected ? access.issue || "Reconnect the original workspace folder."
    : projectPath && access?.disconnected.includes(projectPath) ? "Reconnect the original project folder."
    : projectPath && access?.readOnlyProjects?.includes(projectPath) ? "The project folder is read-only."
    : access?.readOnlyFiles?.includes(fileId) ? "This design file is read-only." : null;
  useLayoutEffect(() => session.setWriteIssue(writeIssue), [session, writeIssue]);
  const closeReason = useDoc((s) => s.closeReason);

  useRunStatusSync(session);
  useCommentsSync(session);
  useFontSync(session);
  useLensSync(session);
  useVersionsSync(session);
  useLibraryWatcher(session);
  useEffect(() => installClipboard(), []);
  // Live auto layout in previews (the browser build of the server's layout pass).
  useEffect(() => void installRelayout(() => docSnapshot().doc), []);
  useEffect(installSelectionSteps, []);
  const projectId = file.data?.projectId ?? null;
  const { session: openSessionId, screen: focusScreen, node: focusNode, revert: revertId, version: versionId } = useSearch();
  useFocusScreen(session, focusScreen ?? focusNode);
  useRevertParam(session, revertId);
  useVersionParam(session, versionId);
  useSessionLink(projectId, fileId, openSessionId);
  const history = useFileSession(fileId, projectId);
  const runAction = useToolAction();
  const setCommandOpen = useApp((s) => s.setCommandOpen);

  useEffect(() => {
    if (file.data) document.title = `${file.data.name} — vanGogh`;
    return () => {
      document.title = "vanGogh";
    };
  }, [file.data]);

  // Settings → Toolbar picks the set; its tools (plus the default set's) get their shortcuts.
  const setId = useApp((s) => s.toolbarSet);
  const customSets = useApp((s) => s.customToolbars);
  const toolbarSet = useMemo(() => getToolbarSet(setId, customSets), [setId, customSets]);
  const setTools = useMemo(() => [...new Set([...toolsInSet(toolbarSet), ...CORE_TOOLS])], [toolbarSet]);
  const toolKeys = useMemo(() => {
    const map: Record<string, () => void> = {};
    for (const id of setTools) {
      const pick = () => (TOOLS[id].kind === "action" ? runAction(id) : useEditor.getState().setTool(id));
      for (const sc of [TOOLS[id].shortcut, ...(TOOLS[id].aliases ?? [])]) if (sc) map[sc] = pick;
    }
    return map;
  }, [runAction, setTools]);

  // Arrow nudges repeat while held (the global hotkey hook ignores key repeat).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || !e.key.startsWith("Arrow") || !onCanvasContext(e)) return;
      if (nudgeSelection(e.key, e.shiftKey)) e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const selectionKey = (fn: () => void) => (e: KeyboardEvent) => {
    if (!onCanvasContext(e)) return false;
    fn();
  };
  const historyKey = (step: "undo" | "redo") => (e: KeyboardEvent) => {
    if (isTyping(e.target)) return false; // inputs keep their own undo
    // A typography control can have focus while the edit is still uncommitted.
    if (useTextSession.getState().session?.history(step)) return;
    void (step === "undo" ? undo() : redo());
  };
  const alignKeys = useMemo(
    () => Object.fromEntries(Object.entries(ALIGN_KEYS).map(([k, edge]) => [`Alt+${k}`, selectionKey(() => alignSelection(edge))])),
    [],
  );
  // 0–9 set the selection's opacity (Figma; "00" = 0%, two quick digits = that %).
  const opacityKeys = useMemo(
    () => Object.fromEntries(Array.from({ length: 10 }, (_, d) => [String(d), (e: KeyboardEvent) => onCanvasContext(e) && selectedIds().length > 0 && (opacityKey(d), true)])),
    [],
  );

  useHotkeys({
    ...toolKeys,
    ...alignKeys,
    ...opacityKeys,
    "Mod+z": historyKey("undo"),
    "Mod+Shift+z": historyKey("redo"),
    Backspace: selectionKey(deleteSelection),
    Delete: selectionKey(deleteSelection),
    "Mod+d": selectionKey(() => void duplicateSelection()),
    // ⇧⌘V lets the browser's paste event through (it carries the system clipboard); ⇧⌘R is the
    // browser's reload otherwise.
    "Mod+Shift+v": (e) => {
      if (!onCanvasContext(e)) return false;
      pasteSpecial("over");
      return false;
    },
    "Mod+Shift+r": selectionKey(() => pasteSpecial("replace")),
    "Mod+g": selectionKey(groupSelection),
    "Mod+Shift+g": selectionKey(ungroupSelection),
    [CHORDS.ungroupAlt]: selectionKey(ungroupSelection),
    "Mod+Alt+g": selectionKey(frameSelection),
    // Figma's ⌘S (not the browser's Save page): wrap the selection in a section.
    "Mod+s": selectionKey(wrapInSection),
    "Shift+a": selectionKey(addAutoLayoutSelection),
    "Alt+Shift+a": selectionKey(removeAutoLayoutSelection),
    // With nothing selected, Tab keeps moving keyboard focus.
    Tab: (e) => onCanvasContext(e) && selectSibling(1),
    "Shift+Tab": (e) => onCanvasContext(e) && selectSibling(-1),
    [CHORDS.distributeH]: selectionKey(() => distributeSelection("horizontal")),
    [CHORDS.distributeV]: selectionKey(() => distributeSelection("vertical")),
    "Ctrl+Alt+t": selectionKey(tidySelection),
    "Mod+Shift+c": selectionKey(() => void copyAsPng()),
    "Mod+Alt+c": selectionKey(copyProperties),
    "Mod+r": selectionKey(() => renameSelection(useEditor.getState().selection, () => useEditor.getState().setLeftSection("layers"))),
    [CHORDS.outline]: () => useEditor.getState().toggleOutlineMode(),
    [CHORDS.outlineFigma]: () => useEditor.getState().toggleOutlineMode(),
    [CHORDS.pixelGrid]: () => useRenderSettings.getState().togglePixelGrid(),
    [CHORDS.rulers]: () => useView.getState().toggleRulers(),
    [CHORDS.layoutGrids]: () => useView.getState().toggleLayoutGrids(),
    [CHORDS.snapPixelGrid]: () => useView.getState().toggleSnapToPixelGrid(),
    ...(CHORDS.pixelPreview ? { [CHORDS.pixelPreview]: () => useRenderSettings.getState().togglePixelPreview() } : {}),
    "Mod+Alt+v": selectionKey(pasteProperties),
    "Mod+Shift+h": selectionKey(toggleVisibleSelection),
    "Mod+Shift+l": selectionKey(toggleLockedSelection),
    "Shift+h": selectionKey(() => flipSelection("horizontal")),
    "Shift+v": selectionKey(() => flipSelection("vertical")),
    "Mod+]": selectionKey(() => reorderSelection("forward")),
    "Mod+[": selectionKey(() => reorderSelection("backward")),
    [CHORDS.bringToFront]: selectionKey(() => reorderSelection("front")),
    [CHORDS.sendToBack]: selectionKey(() => reorderSelection("back")),
    "Mod+a": selectionKey(selectAll),
    "Mod+Shift+a": selectionKey(selectInverse),
    "Mod+Alt+a": selectionKey(selectMatching),
    Enter: selectionKey(enterSelection),
    "Mod+e": selectionKey(flattenSelection),
    [CHORDS.mask]: selectionKey(maskSelection),
    "Mod+Alt+o": selectionKey(outlineStrokeSelection),
    [CHORDS.union]: selectionKey(() => booleanSelection("union")),
    [CHORDS.subtract]: selectionKey(() => booleanSelection("subtract")),
    [CHORDS.intersect]: selectionKey(() => booleanSelection("intersect")),
    [CHORDS.exclude]: selectionKey(() => booleanSelection("exclude")),
    [CHORDS.removeFill]: selectionKey(() => removePaintsSelection("fills")),
    [CHORDS.removeStroke]: selectionKey(() => removePaintsSelection("strokes")),
    [CHORDS.swapFillStroke]: selectionKey(swapFillStrokeSelection),
    "Shift+Enter": selectionKey(selectParent),
    "Mod+Shift+\\": () => useEditor.getState().toggleLeft(),
    [CHORDS.hideUi]: toggleUiVisibility,
    "Alt+l": () => useEditor.getState().collapseLayers(),
    [CHORDS.layersTab]: () => useEditor.getState().setLeftSection("layers"),
    [CHORDS.componentsTab]: () => useEditor.getState().setLeftSection("components"),
    [CHORDS.librariesTab]: () => useLibrariesModal.getState().show(),
    "Alt+n": () => startNewSession(),
    // Zoom keys never reach the browser's page zoom.
    // Held, they keep zooming (Figma).
    "Mod+=": repeating(() => zoomStep(1)),
    "Mod+Shift+=": repeating(() => zoomStep(1)),
    "Mod+-": repeating(() => zoomStep(-1)),
    "Mod+Shift+-": repeating(() => zoomStep(-1)),
    "Mod+0": () => zoomAt(1),
    "Shift+0": () => zoomAt(1),
    "Shift+1": fitAll,
    "Shift+2": fitSelection,
    // N / ⇧N: the next / previous top-level frame, selected and zoomed to (Figma).
    n: selectionKey(() => stepFrame(1)),
    "Shift+n": selectionKey(() => stepFrame(-1)),
    "Mod+/": () => setCommandOpen(true),
    // Figma's actions menu; never the browser's print dialog.
    [CHORDS.actions]: () => setCommandOpen(true),
    "Mod+f": () => useFind.getState().show(),
    "Mod+Shift+e": () => useExportDialog.getState().show(),
    "Mod+Alt+s": () => openVersionDialog({ kind: "save" }),
    [CHORDS.createComponent]: selectionKey(() => void createComponent()),
    [CHORDS.detachInstance]: selectionKey(() => void detachInstances()),
    [CHORDS.goToMain]: selectionKey(() => goToMain()),
    [CHORDS.convertToSlot]: selectionKey(() => void convertToSlot()),
    "Alt+Shift+c": () => toggleDesignCheck(),
    [CHORDS.shortcutsPanel]: () => useShortcutsPanel.getState().toggle(),
    [CHORDS.focusToolbar]: focusToolbar,
    Escape: () => {
      const s = useEditor.getState();
      if (s.drawer && maxWidthQuery(s.drawer === "left" ? editorMetrics.narrow : editorMetrics.small).matches) useEditor.setState({ drawer: null });
      else if (s.quickPromptOpen) s.setQuickPrompt(false);
      else if (s.openThread || s.draftPin) {
        s.setOpenThread(null);
        s.setDraftPin(null);
      }
      else if (s.popoverFor) s.openPopover(null);
      else if (isPreviewing()) exitPreview();
      else if (s.versionsPanel) s.setVersionsPanel(false);
      else if (s.reviewPanel) s.setReviewPanel(false);
      else if (s.checkPanel) s.setCheckPanel(false);
      else if (s.editingText) s.setEditingText(null);
      else if (s.tool !== "move") s.setTool("move");
      else if (s.selection.length) s.select([]);
    },
  });

  const paletteItems = useMemo<PaletteItem[]>(
    () => [
      ...setTools.map((id) => ({
        id: `tool-${id}`,
        group: "Tools",
        label: TOOLS[id].label,
        icon: TOOLS[id].icon,
        shortcut: TOOLS[id].shortcut,
        keywords: TOOLS[id].hint,
        run: () => (TOOLS[id].kind === "action" ? runAction(id) : useEditor.getState().setTool(id)),
      })),
      { id: "design-check", group: "View", label: "Design check", icon: <IconReview />, shortcut: "Alt+Shift+C", keywords: "lint review accessibility contrast spacing problems health", run: toggleDesignCheck },
    ],
    [runAction, setTools],
  );

  if (closeReason === "trashed") return <TrashedFile fileId={fileId} name={file.data?.name} />;
  if (file.isError && !file.data) {
    return (
      <div className="editor-missing">
        <EmptyState icon={<IconMissingFile />} title="Couldn't open this file" description={errorMessage(file.error)} />
      </div>
    );
  }

  return (
    <RuntimeHistory value={history ?? []}>
    <StudioLayout>
      <TopBar file={file.data} />
      <div className="editor__body">

        <LeftPanel />
        <EditorCenter>
          <ErrorBoundary label="the canvas" resetKeys={[fileId]}>
            <CanvasViewport />
          </ErrorBoundary>
          <NativeRequests fileId={fileId} />
          <QuickPrompt />
          <Toolbar set={toolbarSet} />
          <CanvasFooter />
          <BatchRenameDialog />
          <LibrariesModal />
          <FindReplace />
          <ExportDialog fileName={file.data?.name ?? "Export"} />
          {projectId ? <VersionDialogs fileId={fileId} projectId={projectId} /> : null}
        </EditorCenter>
        <ErrorBoundary label="the properties panel" resetKeys={[fileId]} className="render-error--side">
          <RightPanel />
        </ErrorBoundary>
        <ErrorBoundary label="local variables" resetKeys={[fileId]}>
          <VariablesView />
        </ErrorBoundary>
      </div>
      <ShortcutsPanel />
      <CommandPalette extraItems={paletteItems} />
    </StudioLayout>
    </RuntimeHistory>
  );
}
