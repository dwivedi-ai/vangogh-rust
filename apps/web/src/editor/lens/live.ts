import type { NodeId } from "@vangogh/engine";
import { create } from "zustand";
import { api, type LiveApp } from "../../api";
import { errorMessage } from "../../api/queries";

/*
 * Interact mode (U): one captured screen at a time shows its app live (docs/api § Live apps).
 * This holds which screen, the file's live app as the server reports it, and what the frame says
 * (where it is, what failed, Space held for the hand). `LiveFrame` draws it; the canvas starts and
 * leaves it.
 */

/** The capture's viewport height (tools/vangogh-lens/lens.mjs `VH`): a live frame is one screen tall. */
export const LIVE_VIEWPORT_H = 900;
/** How often a starting app is read again. */
export const POLL_MS = 500;
/** How often an app in view says it's still wanted (the server stops one after 10 min). */
const PING_MS = 60_000;

/** Where the frame is now (from the app's own pages). */
interface LivePage {
  path: string;
  title: string;
}

interface LiveState {
  fileId: string | null;
  /** The screen showing its live app. */
  screenId: NodeId | null;
  app: LiveApp | null;
  /** Why there's no app (the server couldn't be asked, or the file isn't from a codebase). */
  error: string | null;
  page: LivePage | null;
  /** The app's own errors, newest last (≤ 20). */
  appErrors: string[];
  /** Space is held inside the frame: the canvas pans. */
  space: boolean;
  /** The page the frame opens on (a comment's), instead of the screen's route. */
  startPath: string | null;
  /** Where commented elements are in the frame now (frame px; null: not shown in this state). */
  livePins: Record<string, { x: number; y: number } | null>;
  /** `path`: open the app there (a comment's page) rather than at the screen's route. */
  enter: (fileId: string, screenId: NodeId, path?: string) => void;
  leave: () => void;
  /** Run the codebase's commands (the app asked: `needsConsent`). */
  consent: () => void;
  /** Start again after a failure. */
  retry: () => void;
  setPage: (page: LivePage) => void;
  addError: (message: string) => void;
  setSpace: (down: boolean) => void;
  setPins: (pins: Record<string, { x: number; y: number } | null>) => void;
}

// One poll/ping loop at a time: a newer `enter`, `leave` or `retry` ends the older one.
let generation = 0;
let pingTimer: ReturnType<typeof setInterval> | null = null;

function stopTimers() {
  generation++;
  if (pingTimer) clearInterval(pingTimer);
  pingTimer = null;
}

async function follow(gen: number, open: () => Promise<LiveApp>) {
  const set = useLive.setState;
  let app: LiveApp;
  try {
    app = await open();
  } catch (e) {
    if (gen === generation) set({ app: null, error: errorMessage(e) });
    return;
  }
  while (gen === generation) {
    set({ app, error: null });
    if (app.status !== "starting") break;
    await new Promise((r) => setTimeout(r, POLL_MS));
    if (gen !== generation) return;
    try {
      app = await api.getLive(app.id);
    } catch (e) {
      set({ error: errorMessage(e) });
      return;
    }
  }
  if (gen !== generation || app.status !== "ready") return;
  startPing(gen, app.id);
}

function startPing(gen: number, id: string) {
  if (pingTimer) clearInterval(pingTimer);
  pingTimer = setInterval(() => {
    if (!useLive.getState().screenId) return;
    api.livePing(id).then(
      (a) => gen === generation && useLive.setState({ app: a }),
      () => {},
    );
  }, PING_MS);
}

/** Back on a screen of a file whose app ran: still running → keep it, else start it again. */
async function resume(gen: number, fileId: string, app: LiveApp) {
  try {
    const now = await api.livePing(app.id);
    if (gen !== generation) return;
    if (now.status === "ready" || now.status === "starting") {
      if (now.status === "ready") {
        useLive.setState({ app: now });
        startPing(gen, now.id);
      } else void follow(gen, () => Promise.resolve(now));
      return;
    }
  } catch {
    // Gone (the server restarted): start it again.
  }
  if (gen === generation) void follow(gen, () => api.liveOpen({ fileId }));
}

export const useLive = create<LiveState>((set, get) => ({
  fileId: null,
  screenId: null,
  app: null,
  error: null,
  page: null,
  appErrors: [],
  space: false,
  startPath: null,
  livePins: {},
  enter: (fileId, screenId, path) => {
    const s = get();
    if (s.fileId === fileId && s.screenId === screenId && !path) return;
    // Another screen of the same file keeps the app (it's one per file).
    const sameApp = s.fileId === fileId && s.app && (s.app.status === "ready" || s.app.status === "starting");
    set({ fileId, screenId, page: null, appErrors: [], space: false, startPath: path ?? null, livePins: {}, ...(sameApp ? {} : { app: null, error: null }) });
    stopTimers();
    if (sameApp) void resume(generation, fileId, s.app!);
    else void follow(generation, () => api.liveOpen({ fileId }));
  },
  leave: () => {
    // The app keeps running a while (coming back is instant); the server stops it when idle.
    if (pingTimer) clearInterval(pingTimer);
    pingTimer = null;
    set({ screenId: null, page: null, appErrors: [], space: false, startPath: null, livePins: {} });
  },
  consent: () => {
    const { fileId, app } = get();
    if (!fileId || !app?.consentKey) return;
    stopTimers();
    const key = app.consentKey;
    set({ app: { ...app, status: "starting", line: "Starting the app" } });
    void follow(generation, () => api.liveOpen({ fileId, consent: true, consentKey: key }));
  },
  retry: () => {
    const { fileId } = get();
    if (!fileId) return;
    stopTimers();
    set({ app: null, error: null, appErrors: [] });
    void follow(generation, () => api.liveOpen({ fileId }));
  },
  setPage: (page) => set({ page }),
  addError: (message) => set((s) => ({ appErrors: [...s.appErrors, message].slice(-20) })),
  setSpace: (space) => set({ space }),
  setPins: (livePins) => set({ livePins }),
}));

/** Forget everything (the editor closed the file). */
export function resetLive() {
  stopTimers();
  useLive.setState({ fileId: null, screenId: null, app: null, error: null, page: null, appErrors: [], space: false, startPath: null, livePins: {} });
}

/**
 * The route a captured screen shows: the one it remembers, or, for screens captured before
 * screens kept it, its name's ("pricing · Desktop" → "/pricing", "Home · Phone" → "/").
 */
export function screenRoute(node: { name: string; screen?: { route?: string } | null }): string {
  const kept = node.screen?.route;
  if (kept) return kept.startsWith("/") ? kept : `/${kept}`;
  const parts = node.name.split(" · ");
  if (parts.length < 2) return "/";
  const name = parts.slice(0, -1).join(" · ").trim();
  return !name || name === "Home" ? "/" : `/${name.replace(/^\/+/, "")}`;
}

/** The frame's `name`: the bridge script acts only in frames named like this. */
export function frameName(screenId: NodeId): string {
  return `vangogh-live:${screenId}`;
}

/** A screen Lens captured (it knows its route, or is named "<route> · <Device>"). */
export function isCapturedScreen(node: { name: string; screen?: { route?: string } | null }): boolean {
  return !!node.screen && (!!node.screen.route || / · (Desktop|Tablet|Phone|Custom)$/.test(node.name));
}
