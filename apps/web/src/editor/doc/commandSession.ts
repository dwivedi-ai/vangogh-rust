import { SESSION_ENDED, SyncError, UNCONFIRMED, type ExecResult, type NodeId } from "@vangogh/engine";
import { toast } from "@vangogh/ui";
import { undoPendingDecision } from "../review/decisions";
import { useEditor } from "../store";
import type { Command } from "./commands";
import { usePreview } from "./preview";
import type { Overrides } from "./geometry";
import { asSystem, flushSelection } from "./selectionSteps";
import type { FileSession } from "./session";
import { currentUndoGroup, endUndoGroup } from "./undoGroups";
import { activeSession, docSnapshot, sameItems } from "./useFileSync";
import { refuseWhilePreviewing } from "./versionPreview";

/*
 * Editor actions: each one dispatches exactly one registered command through the sync session
 * and reports failures as toasts. Gestures pass `clear` to drop their preview once the server
 * has applied the change (or rejected it).
 */

function reportError(err: unknown, what: string): void {
  if (err instanceof SyncError) {
    // The editor shows why the session ended (e.g. "moved to Trash") instead of a toast per request;
    // `no_op` means the document already is what the command asked for, `no_match` that nothing
    // in it is what the command looks for — nothing went wrong;
    // UNCONFIRMED: the connection dropped mid-request, and the resynced canvas shows whether it landed.
    if (err.code === "nothing_to_undo" || err.code === "nothing_to_redo" || err.code === "no_op" || err.code === "no_match" || err.code === SESSION_ENDED || err.code === UNCONFIRMED) return;
    if (err.code === "disconnected" || err.code === "closed") {
      toast({ tone: "warning", title: "Not connected", description: `Couldn't ${what} — the server connection dropped. Reconnecting…` });
      return;
    }
    if (err.code === "timeout") {
      toast({ tone: "warning", title: `Couldn't ${what}`, description: "The server didn't answer in time." });
      return;
    }
  }
  toast({ tone: "danger", title: `Couldn't ${what}`, description: err instanceof Error ? err.message : String(err) });
}

const COMMAND_VERB: Record<string, string> = {
  "node.translate": "move the selection",
  "node.setPosition": "change the position",
  "node.resize": "resize",
  "node.setProperties": "resize",
  "node.delete": "delete",
  "node.duplicate": "duplicate",
  "node.group": "group",
  "node.ungroup": "ungroup",
  "node.frame": "frame the selection",
  "autoLayout.add": "add auto layout",
  "autoLayout.remove": "remove auto layout",
  "autoLayout.set": "change the auto layout",
  "node.setLayout": "change the resizing",
  "node.setConstraints": "change the constraints",
  "node.flip": "flip",
  "node.reorder": "reorder",
  "node.align": "align",
  "node.distribute": "distribute",
  "node.tidy": "tidy up",
  "node.rename": "rename",
  "node.setVisible": "change visibility",
  "node.setLocked": "lock",
  "node.setFill": "change the fill",
  "node.setStroke": "change the stroke",
  "node.setPaints": "change the paints",
  "node.setOpacity": "change opacity",
  "node.setCornerRadius": "change the corner radius",
  "screen.setDevice": "switch the device",
  "screen.duplicateAsDevice": "duplicate the screen",
  "text.create": "create text",
  "text.setContent": "edit the text",
  "text.setStyle": "change the text style",
  "frame.create": "create the frame",
  "shape.createRectangle": "create the rectangle",
  "shape.createEllipse": "create the ellipse",
  "page.create": "add a page",
  "page.rename": "rename the page",
  "page.delete": "delete the page",
  "variable.create": "create the variable",
  "variable.rename": "rename the variable",
  "variable.setValue": "set the value",
  "variable.delete": "delete the variables",
  "variable.createCollection": "create the collection",
  "variable.renameCollection": "rename the collection",
  "variable.deleteCollection": "delete the collection",
  "variable.addMode": "add the mode",
  "variable.renameMode": "rename the mode",
  "variable.removeMode": "delete the mode",
  "variable.setDefaultMode": "set the default mode",
  "variable.bind": "apply the variable",
  "variable.unbind": "detach the variable",
  // Reached through POST /api/files/:id/tokens/import (one undo step of the session), not the socket.
  "variable.import": "import the variables",
  "node.setMode": "set the variable mode",
};

interface RunOptions {
  /** Select what the command suggests (e.g. the layer it created). */
  select?: boolean;
  /** Preview overrides to drop once the command settles. */
  clear?: readonly NodeId[];
  /** Fold into the previous undo step if it had the same key and was under a second ago. */
  mergeKey?: string;
  /** Fold into the open undo step of this group (see `beginUndoGroup`). */
  undoGroup?: string;
}

/**
 * Revert the group's step and forget it, leaving nothing to undo (a new text layer left empty).
 * Resolves false when the server can't (another step came after it): nothing changed then.
 */
export async function discardUndoGroup(group: string): Promise<boolean> {
  endUndoGroup(group);
  const session = activeSession();
  if (!session) return false;
  try {
    await session.discardGroup(group);
    return true;
  } catch (err) {
    if (!(err instanceof SyncError && err.code === "nothing_to_discard")) reportError(err, "remove the empty text");
    return false;
  }
}

/** The latest command started per layer whose preview it clears (see `clearIfLatest`). */
const latestClear = new Map<NodeId, number>();
let clearSeq = 0;

/**
 * Drop preview overrides once a command settles — unless a newer command for the same layer is
 * still in flight (quick successive edits): its preview stays until it lands, so the UI never
 * flashes back to an older value in between. A preview can also change before
 * its command starts (keydown previews, keyup commits). Only clear the exact
 * override this command submitted, even if it is still the latest command.
 */
function clearIfLatest(ids: readonly NodeId[], seq: number, current: boolean, submitted: Overrides): void {
  const done = ids.filter((id) => latestClear.get(id) === seq);
  for (const id of done) latestClear.delete(id);
  if (current && done.length) {
    const preview = usePreview.getState();
    preview.clear(done.filter(id => preview.explicit[id] === submitted[id]));
  }
}

/** A picker, upload or multi-command operation may outlive the editor that started it. */
export function fileGuard() {
  const session = activeSession();
  const id = session?.sessionId;
  const { projectId } = useEditor.getState();
  return () => session === activeSession() && session?.sessionId === id && projectId === useEditor.getState().projectId;
}

/** Run one command. Resolves with its result, or null if it was skipped or failed (already reported). */
export async function run(cmd: Command | null, opts: RunOptions = {}): Promise<ExecResult | null> {
  const session = activeSession();
  if (!cmd || !session || refuseWhilePreviewing()) {
    if (opts.clear) usePreview.getState().clear(opts.clear);
    return null;
  }
  const submitted = opts.clear && usePreview.getState().explicit;
  const seq = ++clearSeq;
  for (const id of opts.clear ?? []) latestClear.set(id, seq);
  // A selection the person just made goes first: the server takes it into this step (UF2.24).
  flushSelection();
  try {
    const undoGroup = opts.undoGroup ?? currentUndoGroup();
    // The server keeps the selection with the undo step and gives it back on ⌘Z (Figma). Huge
    // selections aren't worth the bytes: no restore for them.
    const selection = useEditor.getState().selection;
    const result = await session.exec(cmd.command, cmd.args, {
      ...(undoGroup ? { undoGroup } : opts.mergeKey ? { mergeKey: opts.mergeKey } : {}),
      ...(selection.length <= MAX_RESTORED_SELECTION ? { selection } : {}),
    });
    if (session !== activeSession()) return null;
    if (opts.select && result.select?.length) asSystem(() => useEditor.getState().select(result.select!));
    return result;
  } catch (err) {
    reportError(err, COMMAND_VERB[cmd.command] ?? "apply that change");
    return null;
  } finally {
    if (opts.clear && submitted) clearIfLatest(opts.clear, seq, session === activeSession(), submitted);
  }
}

export const exec = (command: string, args: Record<string, unknown>, opts?: RunOptions) => run({ command, args }, opts);

/** Largest selection sent with a command for ⌘Z to restore. */
const MAX_RESTORED_SELECTION = 2000;

const actionQueues = new WeakMap<FileSession, Promise<void>>();

/**
 * Actions that read the selection and then select their result (⌘D, paste, ⌘Z/⇧⌘Z) run one at a
 * time: each starts once the previous one has finished, its select included. Waiting for the
 * acks (`whenIdle`) isn't enough — the previous action's code after its own `await` (select, smart
 * duplicate's memory) may still run after the next one has read the old selection: ⌘D ⌘D then
 * duplicated the same layers twice. A newly opened file has its own queue and may reuse layer IDs.
 */
export function serial<A extends unknown[]>(fn: (...args: A) => Promise<void>): (...args: A) => Promise<void> {
  return (...args: A) => {
    const session = activeSession();
    if (!session) return Promise.resolve();
    const current = fileGuard();
    const next = (actionQueues.get(session) ?? Promise.resolve()).then(() => current() ? fn(...args) : undefined);
    const settled = next.catch(() => {});
    actionQueues.set(session, settled);
    // An empty queue lets `afterActions` run at once.
    void settled.then(() => { if (actionQueues.get(session) === settled) actionQueues.delete(session); });
    return next;
  };
}

/**
 * Run `fn` once the actions still queued (a ⌘Z just pressed) have landed in this client's document,
 * at once when none are. The server undoes, so the document changes only when its reply arrives:
 * ⇧1 right after ⌘Z fitted the page with the undone paste still in it (a far copy, zoom 1%).
 */
export function afterActions(fn: () => void): void {
  const session = activeSession();
  const queued = session && actionQueues.get(session);
  if (!queued) return fn();
  const current = fileGuard();
  void queued.then(() => { if (current()) fn(); });
}

/**
 * ⌘Z: the server undoes this session's last step and gives back the selection from before it
 * (Figma); the selection now goes with it, for ⇧⌘Z to give back. Commands still in flight (a drag
 * just released) land first. Inside an AI decision's commit window, ⌘Z takes the decision back
 * instead (decisions.ts): it is the person's latest action, and nothing has been sent yet.
 */
export const undo = (): Promise<void> => (refuseWhilePreviewing() || undoPendingDecision() ? Promise.resolve() : undoStep());

/** A status-line action belongs to the editing session that produced it. */
export function undoAction(label = "Undo") {
  const current = fileGuard();
  return { label, run: () => { if (current()) void undo(); } };
}

const undoStep = serial(() => historyStep("undo"));
export const redo = serial(() => historyStep("redo"));

async function historyStep(kind: "undo" | "redo"): Promise<void> {
  const s = activeSession();
  // Undo checks preview and pending AI decisions synchronously, before it enters the queue.
  if (!s || (kind === "redo" && refuseWhilePreviewing())) return;
  flushSelection();
  await s.whenIdle();
  if (s !== activeSession()) return;
  const before = useEditor.getState().selection;
  try {
    const result = kind === "redo" ? await s.redo() : await s.undo(before.length <= MAX_RESTORED_SELECTION ? before : undefined);
    if (s === activeSession()) restoreSelection(result.restoreSelection ?? null, before);
  } catch (err) {
    reportError(err, kind);
  }
}

/**
 * Select what was selected around an undone/redone change (switching page if needed), unless the
 * user changed the selection while the step was in flight.
 */
function restoreSelection(ids: NodeId[] | null, before: readonly NodeId[]): void {
  const doc = docSnapshot().doc;
  if (!ids || !doc) return;
  const ed = useEditor.getState();
  const kept = before.filter((id) => doc.get(id));
  if (!sameItems(ed.selection, kept)) return;
  const live = ids.filter((id) => doc.get(id));
  const page = live.length ? doc.pageOf(live[0]!) : null;
  // The undo's own selection: not a new step.
  asSystem(() => {
    if (page && page !== ed.pageId) ed.setPage(page);
    useEditor.getState().select(live.filter((id) => doc.pageOf(id) === (page ?? ed.pageId)));
  });
}
