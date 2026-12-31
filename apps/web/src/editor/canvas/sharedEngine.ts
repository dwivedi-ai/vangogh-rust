import { CanvasEngine, loadEngineModule, type NodeId, type TextGeometry } from "@vangogh/engine";

// One WebGL context per page, shared across editor mounts. Reads never trigger a load.
const ENGINE_URL = "/engine/vangogh-engine.js";

let shared: Promise<CanvasEngine> | null = null;
/** The engine once it has loaded (for reading what it drew). */
let loaded: CanvasEngine | null = null;

export function preloadCanvasModule() {
  return loadEngineModule(new URL(ENGINE_URL, window.location.href).href);
}

export function sharedEngine(): Promise<CanvasEngine> {
  if (!shared) {
    shared = preloadCanvasModule().then((m) => {
      const canvas = document.createElement("canvas");
      canvas.className = "canvas__skia";
      canvas.setAttribute("aria-hidden", "true");
      loaded = new CanvasEngine(m, canvas);
      return loaded;
    });
    shared.catch(() => {
      shared = null;
    });
  }
  return shared;
}

/** The engine's memory in bytes (0 before it loads): the performance budgets count it. */
export function engineMemory(): number {
  return loaded?.memoryBytes ?? 0;
}

/** Where text layer `id` draws its characters `start..end`, in its own box (null: no engine yet, or not text). */
export function textGeometry(id: NodeId, start: number, end: number): TextGeometry | null {
  try {
    return loaded?.textGeometry(id, start, end) ?? null;
  } catch {
    return null; // the engine failed: nothing to show
  }
}

/**
 * What the Skia canvas shows in a rectangle of the page (client CSS pixels): RGBA pixels at the
 * device's resolution, or null when the Skia canvas isn't drawing (the eyedropper, parity checks).
 */
export function readCanvasPixels(x: number, y: number, w: number, h: number): { width: number; height: number; data: Uint8Array } | null {
  const e = loaded;
  if (!e?.canvas.isConnected) return null;
  const r = e.canvas.getBoundingClientRect();
  const k = e.canvas.width / Math.max(1, r.width);
  return e.readPixels((x - r.left) * k, (y - r.top) * k, w * k, h * k);
}
