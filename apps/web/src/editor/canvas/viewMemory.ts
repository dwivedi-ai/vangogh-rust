/**
 * Where the person left each file: its last page and, per page, the view (creator, 2026-12-15:
 * "when I come back to a project, I should see its last view"). Kept per device in localStorage,
 * like Figma's per-user viewport; never written into the shared document.
 *
 * A view is stored as the world point at the canvas centre plus the zoom, so it reopens on the same
 * spot in a canvas of a different size.
 */
const KEY = "vangogh:views";
/** Files remembered; the least recently opened are dropped first. */
const MAX_FILES = 200;
const SAVE_DELAY_MS = 400;

interface SavedView { cx: number; cy: number; zoom: number }
interface FileViews { at: number; page: string | null; pages: Record<string, SavedView> }
type Views = Record<string, FileViews>;

let cache: Views | null = null;
let timer: ReturnType<typeof setTimeout> | null = null;

function load(): Views {
  if (cache) return cache;
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    cache = raw && typeof raw === "object" && !Array.isArray(raw) ? (raw as Views) : {};
  } catch {
    cache = {};
  }
  return cache;
}

function flush() {
  if (timer) clearTimeout(timer);
  timer = null;
  if (!cache) return;
  const files = Object.entries(cache);
  if (files.length > MAX_FILES) {
    files.sort((a, b) => b[1].at - a[1].at);
    cache = Object.fromEntries(files.slice(0, MAX_FILES));
  }
  try {
    localStorage.setItem(KEY, JSON.stringify(cache));
  } catch {
    // Storage full or blocked: the view is a convenience, never an error.
  }
}

function schedule() {
  if (timer) clearTimeout(timer);
  timer = setTimeout(flush, SAVE_DELAY_MS);
}

if (typeof window !== "undefined") window.addEventListener("pagehide", flush);

function entry(fileId: string): FileViews {
  const views = load();
  return (views[fileId] ??= { at: Date.now(), page: null, pages: {} });
}

const valid = (v: SavedView | undefined): v is SavedView =>
  !!v && [v.cx, v.cy, v.zoom].every(Number.isFinite) && v.zoom > 0;

/** The page the person last had open in this file. */
export function rememberedPage(fileId: string): string | null {
  return load()[fileId]?.page ?? null;
}

/** The view the person left this page at, if any. */
export function rememberedView(fileId: string, pageId: string): SavedView | null {
  const v = load()[fileId]?.pages[pageId];
  return valid(v) ? v : null;
}

export function rememberPage(fileId: string, pageId: string) {
  const e = entry(fileId);
  if (e.page === pageId) return;
  e.page = pageId;
  e.at = Date.now();
  schedule();
}

export function rememberView(fileId: string, pageId: string, view: SavedView) {
  if (!valid(view)) return;
  const e = entry(fileId);
  e.page = pageId;
  e.at = Date.now();
  e.pages[pageId] = view;
  schedule();
}

/** Tests only. */
export function resetViewMemory() {
  if (timer) clearTimeout(timer);
  timer = null;
  cache = null;
}
