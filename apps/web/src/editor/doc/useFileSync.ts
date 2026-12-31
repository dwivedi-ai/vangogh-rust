import { useEffect, useMemo, useRef, useSyncExternalStore } from "react";
import { previewDraft, type DocMirror, type Op, type RunState } from "@vangogh/engine";
import { commitPending, decidedState, NO_DECISIONS, useDecisions, type Decision } from "../review/decisions";
import { previewDoc, useVersionPreview } from "./versionPreview";
import { currentUndoGroup, endUndoGroup } from "./undoGroups";
import { dismissStatus } from "../messages";
import { EMPTY_ACTIVITY, EMPTY_SNAPSHOT, FileSession, type ActivitySnapshot, type DocSnapshot } from "./session";

/*
 * The editor shows one file at a time, so the open session is a module-level singleton. React
 * reads it through `useDoc(selector)` (the document) and `useActivity(selector)` (AI runs and
 * requests in flight); imperative code (keyboard actions, tools) uses `activeSession()`.
 *
 * The document people see is the server's with the AI decisions in their commit window applied
 * (decisions.ts): an accepted change shows at once on every surface (canvas, layers, inspector,
 * selection, review), and Undo inside the window takes it back everywhere. Nothing is sent until
 * the window ends, and an edit in the meantime lands the decision first (FileSession), so what
 * people edit is what they see. Only the renderer's sync reads the server's own document
 * (`liveSnapshot`); it draws the decided changes as a preview.
 */

let active: FileSession | null = null;
let unsubscribeActive: (() => void) | null = null;
const listeners = new Set<() => void>();
const actListeners = new Set<() => void>();
const notify = () => listeners.forEach((l) => l());
const notifyActivity = () => {
  actListeners.forEach((l) => l());
  // What the waiting decisions accept follows the runs' staged ops.
  if (useDecisions.getState().list.length) notify();
};
useDecisions.subscribe(notify);
useVersionPreview.subscribe(notify);

function setActive(session: FileSession | null): void {
  if (active === session) return;
  seen = null;
  shown = null;
  unsubscribeActive?.();
  active = session;
  const off = session ? [session.subscribe(notify), session.subscribeActivity(notifyActivity)] : [];
  unsubscribeActive = () => off.forEach((f) => f());
  notify();
  notifyActivity();
}

export function activeSession(): FileSession | null {
  return active;
}

/** The server's document, without the decisions in their commit window (the renderer's sync). */
export function liveSnapshot(): DocSnapshot {
  return active?.getSnapshot() ?? EMPTY_SNAPSHOT;
}

let seen: { live: DocSnapshot; runs: ReadonlyMap<string, RunState>; list: readonly Decision[]; accepted: readonly Op[]; snap: DocSnapshot } | null = null;
/**
 * Added to the server's `version` once decisions have shown: it grows whenever the decided
 * document comes or goes, so `version` still changes (and only grows) with what people see.
 */
let offset = 0;

/** The document people see: a version being previewed (read-only), else the server's with what the waiting decisions accept applied. */
export function docSnapshot(): DocSnapshot {
  const live = liveSnapshot();
  const version = previewDoc();
  return version ? versionSnapshot(live, version) : seenSnapshot(live, activitySnapshot().runs, useDecisions.getState().list);
}

let shown: { live: DocSnapshot; doc: DocMirror; snap: DocSnapshot } | null = null;

/** A previewed version in place of the document (versions/history.ts); `version` grows like the decided one's. */
function versionSnapshot(live: DocSnapshot, doc: DocMirror): DocSnapshot {
  if (shown && shown.live === live && shown.doc === doc) return shown.snap;
  if (shown?.doc !== doc) offset += 1;
  seen = null;
  shown = { live, doc, snap: { ...live, doc, version: live.version + offset, canUndo: false, canRedo: false } };
  return shown.snap;
}

/** `live` with what `list` accepts of `runs` applied (memoized: same inputs, same snapshot). */
export function seenSnapshot(live: DocSnapshot, runs: ReadonlyMap<string, RunState>, list: readonly Decision[]): DocSnapshot {
  // Every mounted layer reads this snapshot. Split large suggestions once per store update.
  if (seen && seen.live === live && seen.runs === runs && seen.list === list) return seen.snap;
  const accepted = live.doc && list.length ? decidedState(runs, list).accepted : NO_OPS;
  if (seen && seen.live === live && (seen.accepted === accepted || (accepted.length && sameItems(seen.accepted, accepted)))) {
    seen.runs = runs;
    seen.list = list;
    return seen.snap;
  }
  if (!accepted.length && offset === 0) return live;
  if (accepted.length || seen?.accepted.length || shown) offset += 1; // the decided (or a version's) document came, changed or went
  shown = null;
  const doc = accepted.length ? previewDraft(live.doc!, accepted).doc : live.doc;
  seen = { live, runs, list, accepted, snap: { ...live, doc, version: live.version + offset } };
  return seen.snap;
}

const NO_OPS: readonly Op[] = NO_DECISIONS.accepted;

export function activitySnapshot(): ActivitySnapshot {
  return active?.getActivity() ?? EMPTY_ACTIVITY;
}

/** Called whenever the open session's document snapshot changes (for stores derived from several sources). */
export function subscribeDoc(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function subscribeActivity(listener: () => void): () => void {
  actListeners.add(listener);
  return () => actListeners.delete(listener);
}

/**
 * Open the file's sync session for as long as the calling component is mounted. Returns the
 * session; read its state with `useDoc`.
 */
export function useFileSync(fileId: string): FileSession {
  const session = useMemo(() => new FileSession(fileId), [fileId]);
  useEffect(() => {
    // A mount immediately replayed or abandoned by React must not allocate a
    // second editing session, connect a socket and abort its handshake.
    let mounted = true;
    queueMicrotask(() => { if (mounted) session.start(); });
    setActive(session);
    return () => {
      mounted = false;
      commitPending(); // an AI decision still in its commit window lands before the file closes
      if (active === session) {
        const group = currentUndoGroup();
        if (group) endUndoGroup(group);
        dismissStatus();
        setActive(null);
      }
      session.stop();
    };
  }, [session]);
  return session;
}

/** A selector hook over one of the session's stores: re-renders only when the selected value changes. */
function useStore<S, T>(subscribe: (l: () => void) => () => void, snapshot: () => S, selector: (s: S) => T, isEqual: (a: T, b: T) => boolean): T {
  const cache = useRef<{ snap: S; selector: (s: S) => T; value: T } | null>(null);
  const get = () => {
    const snap = snapshot();
    const c = cache.current;
    if (c && c.snap === snap && c.selector === selector) return c.value;
    const next = selector(snap);
    const value = c && isEqual(c.value, next) ? c.value : next;
    cache.current = { snap, selector, value };
    return value;
  };
  return useSyncExternalStore(subscribe, get, get);
}

/**
 * Select a value from the open document. Re-renders only when the selected value changes
 * (by `isEqual`, default `Object.is`), so components that read one node ignore edits elsewhere.
 */
export function useDoc<T>(selector: (s: DocSnapshot) => T, isEqual: (a: T, b: T) => boolean = Object.is): T {
  return useStore(subscribeDoc, docSnapshot, selector, isEqual);
}

/** Select from the file's activity (AI runs, requests in flight), which changes far more often than the document. */
export function useActivity<T>(selector: (s: ActivitySnapshot) => T, isEqual: (a: T, b: T) => boolean = Object.is): T {
  return useStore(subscribeActivity, activitySnapshot, selector, isEqual);
}

/** Shallow array equality, for selectors that build id lists. */
export function sameItems<T>(a: readonly T[], b: readonly T[]): boolean {
  return a.length === b.length && a.every((x, i) => Object.is(x, b[i]));
}
