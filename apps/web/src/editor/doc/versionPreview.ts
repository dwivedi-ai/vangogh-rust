import type { DocMirror, NodeId, VersionInfo } from "@vangogh/engine";
import { create } from "zustand";
import { say } from "../messages";

/** The version previewed on the canvas (versions/history.ts), read by the document store (useFileSync). */
interface VersionPreview {
  /** The version shown. */
  version: VersionInfo;
  /** Its document, once loaded (null while it loads). */
  doc: DocMirror | null;
  /** The page shown before the preview, to go back to. */
  returnPage: NodeId | null;
}

export const useVersionPreview = create<{ preview: VersionPreview | null }>()(() => ({ preview: null }));

/** The document a preview shows, if one is open and loaded. */
export const previewDoc = (): DocMirror | null => useVersionPreview.getState().preview?.doc ?? null;

/** Edits wait while a version is shown: true (and a calm line saying why) when one is. */
export function refuseWhilePreviewing(): boolean {
  if (!useVersionPreview.getState().preview) return false;
  say({ tone: "info", text: "This is an earlier version. Restore it, or go back to the current version to edit." });
  return true;
}
