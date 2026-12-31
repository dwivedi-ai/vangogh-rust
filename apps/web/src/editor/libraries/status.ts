import type { ChangeSet, DocMirror, LibraryUpdates, NodeId } from "@vangogh/engine";
import { useEffect } from "react";
import { queryClient } from "../../api/client";
import { keys, useLibraryPreview, useLibraryUpdates } from "../../api/queries";
import type { DocSnapshot, FileSession } from "../doc/session";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { changedCount } from "./model";

/*
 * The quiet signals (Figma § 11, no toast): a dot on the Libraries icons and a row in file
 * notifications when a library this file uses published changes, or when this file's own library
 * has unpublished changes.
 */

export interface LibraryStatus {
  updates: readonly LibraryUpdates[];
  /** Items a newer version changed (what Update takes). */
  changed: number;
  /** Changes of this file's own library since it last published (0 when it never published). */
  unpublished: number;
}

const NO_UPDATES: readonly LibraryUpdates[] = [];

export function useLibraryStatus(): LibraryStatus {
  const fileId = useEditor((s) => s.fileId);
  const updates = useLibraryUpdates(fileId).data ?? NO_UPDATES;
  const preview = useLibraryPreview(fileId).data;
  return { updates, changed: changedCount(updates), unpublished: preview?.published != null ? preview.changes.length : 0 };
}

/**
 * What the file has of libraries: changes when an item is copied in, updated, or taken back by
 * undo. Library items sit under Definitions — a variable under its collection.
 */
export function libraryCopies(s: DocSnapshot): string {
  const doc = s.doc;
  const defs = doc?.definitions();
  if (!doc || !defs) return "";
  let out = "";
  const add = (id: NodeId) => {
    const n = doc.get(id);
    if (n?.library) out += `${id}@${n.library.version};`;
    return n;
  };
  for (const id of doc.children(defs)) {
    if (add(id)?.kind === "variableCollection") for (const v of doc.children(id)) add(v);
  }
  return out;
}

/** How long the file's own library waits after an edit to its components, styles or variables before it is compared again. */
const OWN_LIBRARY_DEBOUNCE_MS = 1500;

/**
 * Whether a change can change what this file would publish: it touched a main component (or a
 * layer inside one), a style or a variable, or deleted something (gone, so unknown).
 */
export function touchesOwnLibrary(doc: DocMirror | null, changes: ChangeSet): boolean {
  if (changes.deleted.length) return true;
  if (!doc) return false;
  const own = (id: NodeId) => {
    for (const a of [id, ...doc.ancestors(id)]) {
      const k = doc.get(a)?.kind;
      if (k === "component" || k === "componentSet" || k === "style" || k === "variable" || k === "variableCollection" || k === "definitions") return true;
    }
    return false;
  };
  return [...changes.created, ...changes.updated, ...changes.reparented].some(own);
}

/**
 * Keep the library signals fresh without polling (mounted once, in the editor):
 * - a library this file enabled or uses, or this file's own, published: the server says so on
 *   the file's socket (`library.published`), and every library query re-reads;
 * - reconnected (a publish may have gone by unseen): this file's updates re-read;
 * - what the file has of libraries changed (an item copied in, updated, undone): its updates;
 * - its own components, styles or variables changed: what it would publish, once edits pause.
 */
export function useLibraryWatcher(session: FileSession): void {
  const fileId = session.fileId;
  const copies = useDoc(libraryCopies);
  useEffect(() => {
    void queryClient.invalidateQueries({ queryKey: keys.libraryUpdates(fileId) });
  }, [fileId, copies]);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const off = session.onSyncEvent((e) => {
      if (e.type === "library") void queryClient.invalidateQueries({ queryKey: keys.libraries });
      else if (e.type === "document") void queryClient.invalidateQueries({ queryKey: keys.libraryUpdates(fileId) });
      else if (e.type === "applied" && touchesOwnLibrary(session.getSnapshot().doc ?? null, e.changes)) {
        clearTimeout(timer);
        timer = setTimeout(() => void queryClient.invalidateQueries({ queryKey: keys.libraryPreview(fileId) }), OWN_LIBRARY_DEBOUNCE_MS);
      }
    });
    return () => {
      off();
      clearTimeout(timer);
    };
  }, [session, fileId]);
}
