import { DocMirror, type Document, type NodeId, type Person, type VersionCompare, type VersionInfo } from "@vangogh/engine";
import { useEffect } from "react";
import { create } from "zustand";
import { api } from "../../api";
import { queryClient } from "../../api/client";
import { errorMessage, keys, reread } from "../../api/queries";
import { plural } from "../../lib/text";
import { relativeTime } from "../../lib/time";
import { fileGuard, undoAction } from "../doc/actions";
import { asSystem } from "../doc/selectionSteps";
import type { FileSession } from "../doc/session";
import { activeSession } from "../doc/useFileSync";
import { setImageVersion } from "../paint/images";
import { useVersionPreview } from "../doc/versionPreview";
import { say } from "../messages";
import { useEditor } from "../store";

export { useVersionPreview } from "../doc/versionPreview";

/*
 * Version history (S4.4c; Figma's File ▸ Show version history, docs/api/local-server-api.md §
 * Versions). The server records versions; this module holds what the panel previews.
 *
 * Previewing a version shows it everywhere at once — canvas, layers, inspector — read-only: the
 * document people see is the version's (useFileSync), the renderer loads it (SkiaCanvas), and its
 * images come from the version (images.ts). Edits and undo are refused with a calm line until
 * people go back to the current version or restore this one.
 */

/** The version dialogs: Save to version history (⌥⌘S), Name this version, Edit version info, Purge. */
export type VersionDialog =
  | { kind: "save" }
  | { kind: "name"; version: VersionInfo }
  | { kind: "rename"; version: VersionInfo }
  | { kind: "purge"; version: VersionInfo };

export const useVersionDialog = create<{ dialog: VersionDialog | null }>()(() => ({ dialog: null }));
export const openVersionDialog = (dialog: VersionDialog | null) => useVersionDialog.setState({ dialog });

export const isPreviewing = (): boolean => useVersionPreview.getState().preview !== null;

/** What a version is called in the list: its name, else the first line of its summary. */
export function versionTitle(v: VersionInfo): string {
  return v.tags[0]?.name ?? (v.summary.split("\n")[0]?.trim() || "Version");
}

const YOU = (p: Person) => (p.email === "" ? "You" : p.name);

/** Who made it: "vanGogh AI · accepted by You", "You", "vanGogh". */
export function versionByline(v: VersionInfo): string {
  switch (v.kind.type) {
    case "runAccepted":
      return `vanGogh AI · accepted by ${YOU(v.kind.acceptedBy)}`;
    case "runApplied":
      return "vanGogh AI · applied";
    case "checkpoint":
      return v.kind.reason === "idle" ? "Autosave" : "Autosave · file closed";
    case "restore":
      return `${YOU(v.author)} · restore`;
    default:
      return [v.author, ...v.coAuthors].map(YOU).join(", ");
  }
}

/** When: "5m ago", "Oct 3". */
export const versionTime = (v: { time: number }, now = Date.now()) => relativeTime(new Date(v.time * 1000).toISOString(), now);

/** How many layers a compare counts (added, removed or changed). */
export function layersChanged(l: { added: number; removed: number; changed: number }): number {
  return l.added + l.removed + l.changed;
}

/** What a version changed, against the version before it (the history row). */
export function changedSincePrevious(c: VersionCompare): string {
  const n = layersChanged(c.layers);
  if (c.against === null) return `The first version: ${plural(n, "layer")}`;
  return n === 0 ? "No layers changed since the previous version" : `${plural(n, "layer")} changed since the previous version`;
}

/** How a version differs from the current file: what restoring it would change (the preview banner). */
export function differsFromCurrent(n: number): string {
  return n === 0 ? "same as the current version" : `${plural(n, "layer")} ${n === 1 ? "differs" : "differ"} from the current version`;
}

let loadSeq = 0;

/** Preview a version on the canvas (read-only). */
export async function previewVersion(fileId: string, version: VersionInfo): Promise<void> {
  const seq = ++loadSeq;
  const prev = useVersionPreview.getState().preview;
  const returnPage = prev ? prev.returnPage : useEditor.getState().pageId;
  if (!prev) useEditor.getState().select([]);
  useVersionPreview.setState({ preview: { version, doc: prev?.doc ?? null, returnPage } });
  try {
    const document = (await api.versionContent(fileId, version.id)) as Document;
    if (seq !== loadSeq || useVersionPreview.getState().preview?.version.id !== version.id) return;
    const doc = new DocMirror(document);
    setImageVersion(version.id);
    useVersionPreview.setState({ preview: { version, doc, returnPage } });
    // The page shown stays when the version has it (Figma); else its first page.
    const page = useEditor.getState().pageId;
    if (!page || !doc.get(page)) {
      const first = doc.pages()[0];
      if (first) useEditor.getState().setPage(first);
    }
  } catch (err) {
    if (seq !== loadSeq) return;
    exitPreview();
    say({ tone: "failed", text: "Couldn't open that version.", detail: errorMessage(err), ttl: 6000 });
  }
}

/** Back to the current version (the live, editable file). */
export function exitPreview(): void {
  const prev = useVersionPreview.getState().preview;
  if (!prev) return;
  loadSeq += 1;
  setImageVersion(null);
  useVersionPreview.setState({ preview: null });
  const ed = useEditor.getState();
  ed.select([]);
  if (prev.returnPage && prev.returnPage !== ed.pageId) ed.setPage(prev.returnPage);
}

/** Restore a version: one undoable change on this session's history, then a "restore" version. */
export async function restoreVersion(fileId: string, version: VersionInfo): Promise<boolean> {
  const session = activeSession();
  const sessionId = session?.sessionId ?? null;
  if (!session || session.fileId !== fileId || sessionId === null) {
    say({ tone: "failed", text: "Couldn't restore: not connected to the vanGogh server." });
    return false;
  }
  const current = fileGuard();
  try {
    // What the person did before lands first (a waiting AI decision, edits in flight).
    await session.settle();
    if (!current()) return false;
    const r = await api.restoreVersion(fileId, version.id, sessionId);
    if (!current()) return false;
    exitPreview();
    session.noteHistory(r.canUndo, r.canRedo);
    if (!r.txId) say({ tone: "info", text: "The file already is like this version. Nothing changed." });
    else
      say({
        tone: "done",
        text: `Restored “${versionTitle(version)}”`,
        action: undoAction(),
        ttl: 6000,
      });
    return true;
  } catch (err) {
    say({ tone: "failed", text: "Couldn't restore that version.", detail: errorMessage(err), ttl: 6000 });
    return false;
  }
}

/**
 * Restore one screen from a version (D33): its layers as they were, today's components unless
 * `components` opts some in. One undoable change on this session's history; the restored screen
 * is selected on the current version.
 */
export async function restoreScreen(fileId: string, version: VersionInfo, screen: NodeId, name: string, components: readonly NodeId[]): Promise<boolean> {
  const session = activeSession();
  const sessionId = session?.sessionId ?? null;
  if (!session || session.fileId !== fileId || sessionId === null) {
    say({ tone: "failed", text: "Couldn't restore: not connected to the vanGogh server." });
    return false;
  }
  const current = fileGuard();
  try {
    await session.settle(); // what the person did before lands first
    if (!current()) return false;
    const r = await api.restoreScreen(fileId, version.id, screen, sessionId, components);
    if (!current()) return false;
    exitPreview();
    session.noteHistory(r.canUndo, r.canRedo);
    if (!r.txId) say({ tone: "info", text: `“${name}” already is like this version. Nothing changed.` });
    else {
      say({ tone: "done", text: `Restored “${name}” from “${versionTitle(version)}”`, action: undoAction(), ttl: 6000 });
      asSystem(() => useEditor.getState().select([screen]));
    }
    return true;
  } catch (err) {
    say({ tone: "failed", text: `Couldn't restore “${name}”.`, detail: errorMessage(err), ttl: 6000 });
    return false;
  }
}

/** "Also restore Button — used on 12 other screens" (or deleted since). */
export function componentOptIn(c: { name: string; removed: boolean; otherScreens: number; otherInstances: number }): { label: string; detail: string } {
  const label = `Also restore ${c.name}`;
  if (c.removed) return { label, detail: "deleted since" };
  if (c.otherScreens) return { label, detail: `used on ${plural(c.otherScreens, "other screen")}` };
  if (c.otherInstances) return { label, detail: `${plural(c.otherInstances, "other instance")}` };
  return { label, detail: "used only here" };
}

/** How long the preview banner waits after the file changes before it compares again. */
export const LIVE_COMPARE_DEBOUNCE_MS = 500;

/**
 * Keep the open file's history fresh: the sync socket says when it changed (a version recorded,
 * named or purged). While previewing a version, refresh the comparison after edits to the
 * current file. A file switch leaves any preview.
 */
export function useVersionsSync(session: FileSession) {
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const off = session.onSyncEvent((e) => {
      if (e.type === "versions") void reread(queryClient, { queryKey: keys.versions(session.fileId) });
      else if ((e.type === "applied" || e.type === "document") && isPreviewing()) {
        clearTimeout(timer);
        timer = setTimeout(() => {
          const v = useVersionPreview.getState().preview?.version.id;
          if (v) void reread(queryClient, { queryKey: keys.versionCompare(session.fileId, v, "live") });
        }, LIVE_COMPARE_DEBOUNCE_MS);
      }
    });
    return () => {
      off();
      clearTimeout(timer);
      exitPreview();
    };
  }, [session]);
}
