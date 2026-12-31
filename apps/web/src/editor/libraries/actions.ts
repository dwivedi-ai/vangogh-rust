import type { Definitions, NodeId } from "@vangogh/engine";
import { api } from "../../api";
import { queryClient } from "../../api/client";
import { errorMessage, keys } from "../../api/queries";
import { commitPending } from "../review/decisions";
import { say } from "../messages";
import { run } from "../doc/actions";
import type { Command } from "../doc/commands";
import { activeSession } from "../doc/useFileSync";
import { refuseWhilePreviewing } from "../doc/versionPreview";
import { useEditor } from "../store";

/*
 * What the Libraries modal, the Assets panel and the Design tab do with libraries. Enabling and
 * disabling are commands (`library.enable` / `library.disable`); inserting a library component is
 * `instance.create` with the library's definitions as `from` (copied in once); taking updates is
 * `POST …/library/update` — `library.update` per library, one undo step of this session.
 */

/** The library queries (lists, previews, updates) after something changed them: done once the shown ones have refetched. */
function refreshLibraries(): Promise<void> {
  return queryClient.invalidateQueries({ queryKey: keys.libraries });
}

export const enableLibrary = (file: string, name: string) => run({ command: "library.enable", args: { file, name } });

/** Remove a library from the file: what the file uses of it stays (its own copies). */
export const disableLibrary = (file: string) => run({ command: "library.disable", args: { file } });

/** The query of a library's definitions for `keys` (for `useQuery` and `libraryDefinitions`). */
export const definitionsQuery = (file: string, keys: readonly string[]) => ({
  queryKey: ["libraries", "definitions", file, keys.join(",")],
  queryFn: () => api.libraryDefinitions(file, [...keys]),
  staleTime: 10_000,
});

/** A library's definitions for `keys` (cached: a drag asks on pointer-down, the drop uses it). */
export function libraryDefinitions(file: string, keys: readonly string[]): Promise<Definitions> {
  return queryClient.fetchQuery(definitionsQuery(file, keys));
}

/**
 * Take updates (per library: every item, or `items`), as one undo step of this editing session.
 * Waits for edits in flight and lands a decision in its commit window first, so the update comes
 * after what the person did before. The error message, or null.
 */
export async function takeUpdates(updates: { file: string; items?: string[] }[]): Promise<string | null> {
  const session = activeSession();
  const fileId = useEditor.getState().fileId;
  if (!updates.length || refuseWhilePreviewing()) return null;
  const sid = session?.sessionId;
  if (!session || !fileId || sid == null) return "Not connected to the vanGogh server.";
  commitPending();
  await session.whenIdle();
  try {
    const out = await api.updateLibraries(fileId, sid, updates);
    session.noteHistory(out.canUndo, out.canRedo);
    return null;
  } catch (err) {
    return errorMessage(err);
  } finally {
    void refreshLibraries();
  }
}

/**
 * Swap library (Figma § 11): what this file uses from library `from` comes from `to` instead, as
 * one undo step of this editing session (after edits in flight and a decision in its commit
 * window). The "None found: …" warnings (items that stay linked to `from`), or the error message.
 */
export async function swapLibrary(from: string, to: string, stylesInInstances: boolean): Promise<{ warnings: string[] } | { error: string }> {
  const session = activeSession();
  const fileId = useEditor.getState().fileId;
  if (refuseWhilePreviewing()) return { error: "Leave the version preview first." };
  const sid = session?.sessionId;
  if (!session || !fileId || sid == null) return { error: "Not connected to the vanGogh server." };
  commitPending();
  await session.whenIdle();
  try {
    const out = await api.swapLibrary(fileId, sid, { from, to, stylesInInstances });
    session.noteHistory(out.canUndo, out.canRedo);
    return { warnings: out.warnings };
  } catch (err) {
    return { error: errorMessage(err) };
  } finally {
    void refreshLibraries();
  }
}

/** Publish the chosen changes of this file's library. The new version, or the error message. */
export async function publishLibrary(fileId: string, description: string, items: { key: string; hash: string }[]): Promise<{ version: number } | { error: string }> {
  try {
    const out = await api.publishLibrary(fileId, { description, items });
    // "Published version N" shows with the file's new state, never beside "Not published".
    await refreshLibraries();
    return { version: out.version };
  } catch (err) {
    void refreshLibraries();
    return { error: errorMessage(err) };
  }
}

/** Insert an instance of library component `component` (its id in the library: an item, or a variant of a set) at `x, y` in `parent`, or the slot `position` of an auto-layout parent. */
export async function insertLibraryInstance(
  file: string,
  item: string,
  component: NodeId,
  place: { parent: NodeId; x?: number; y?: number; position?: number },
): Promise<string | null> {
  let from: Definitions;
  try {
    from = await libraryDefinitions(file, [item]);
  } catch (err) {
    return errorMessage(err);
  }
  await run({ command: "instance.create", args: { component, ...place, from } }, { select: true });
  return null;
}

/**
 * ⌥-drop of a library component on an instance: swap it (keeping text). `instance.swap` with the
 * library's definitions as `from` copies in what the file lacks: one command, one undo step.
 */
async function swapToLibraryComponent(file: string, item: string, component: NodeId, instance: NodeId): Promise<string | null> {
  let from: Definitions;
  try {
    from = await libraryDefinitions(file, [item]);
  } catch (err) {
    return errorMessage(err);
  }
  await run({ command: "instance.swap", args: { id: instance, component, carry: "textOnly", from } }, { select: true });
  return null;
}

/**
 * A library component dropped on the canvas (Assets): `drop` is what the drop does with a local
 * main (`instance.create`, or with ⌥ `instance.swap`), its component being the library's id.
 */
export async function dropLibraryAsset(drop: Command, library: { file: string; item: string }): Promise<void> {
  const args = drop.args as { component: NodeId; id?: NodeId; parent?: NodeId; x?: number; y?: number; position?: number };
  const err =
    drop.command === "instance.swap" && args.id
      ? await swapToLibraryComponent(library.file, library.item, args.component, args.id)
      : await insertLibraryInstance(library.file, library.item, args.component, { parent: args.parent!, x: args.x, y: args.y, position: args.position });
  if (err) say({ tone: "failed", text: "Couldn't insert the library component.", detail: err, ttl: 6000 });
}
