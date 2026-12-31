import type { ColorProfile, Document, NodeId, Op } from "./generated";

/*
 * The Rust engine in the browser (`crates/vangogh-wasm`, built with Emscripten): a copy of the
 * synced document drawn with Skia into a WebGL2 canvas. This file is the glue: it loads the
 * module, creates the WebGL context the engine draws into, and passes JSON across the C ABI.
 *
 * Build the module with `pnpm build:wasm` (it lands in `apps/web/public/engine/`).
 */

/** The Emscripten module's surface we use. */
export interface EngineModule {
  HEAPU8: Uint8Array;
  GL: {
    createContext(canvas: HTMLCanvasElement, attrs: Record<string, unknown>): number;
    makeContextCurrent(handle: number): boolean;
    getContext(handle: number): { GLctx: WebGL2RenderingContext } | null;
  };
  UTF8ToString(ptr: number): string;
  _malloc(size: number): number;
  _free(ptr: number): void;
  _vangogh_init_gl(w: number, h: number, dpr: number): number;
  _vangogh_resize(w: number, h: number, dpr: number): number;
  _vangogh_load(ptr: number, len: number): number;
  _vangogh_apply(ptr: number, len: number): number;
  _vangogh_set_page(ptr: number, len: number): number;
  _vangogh_set_view(zoom: number, panX: number, panY: number): number;
  _vangogh_set_overrides(ptr: number, len: number): number;
  _vangogh_set_suggestion(ptr: number, len: number, more: number): number;
  _vangogh_suggestion_current(): number;
  _vangogh_set_preview(ptr: number, len: number): number;
  _vangogh_set_outline(on: number): number;
  _vangogh_set_canvas_color(r: number, g: number, b: number): number;
  _vangogh_set_pixel_preview(on: number): number;
  _vangogh_set_motion(on: number): number;
  _vangogh_read_pixels(x: number, y: number, w: number, h: number): number;
  _vangogh_frame(): number;
  _vangogh_last_error(): number;
  _vangogh_stats(): number;
  _vangogh_put_image(hashPtr: number, hashLen: number, w: number, h: number, rgbaPtr: number): number;
  _vangogh_missing_images(): number;
  _vangogh_text_geometry(idPtr: number, idLen: number, start: number, end: number): number;
  _vangogh_put_font(familyPtr: number, familyLen: number, weight: number, italic: number, dataPtr: number, dataLen: number, index: number, fallbackPtr: number, fallbackLen: number): number;
  _vangogh_reset_fonts(charsPtr: number, charsLen: number): number;
  _vangogh_missing_fonts(all: number): number;
  _vangogh_missing_chars(all: number): number;
}

/** A font face a page uses. */
export interface UsedFont {
  family: string;
  weight: number;
  italic: boolean;
}

export class EngineError extends Error {}

const modules = new Map<string, Promise<EngineModule>>();

/**
 * Load (once per URL) the engine module. Rejects when it isn't built or the browser can't run
 * it; callers fall back to another renderer.
 */
export function loadEngineModule(url: string): Promise<EngineModule> {
  let p = modules.get(url);
  if (!p) {
    p = (async () => {
      const mod = (await import(/* @vite-ignore */ url)) as { default: (opts?: object) => Promise<EngineModule> };
      return mod.default();
    })();
    modules.set(url, p);
    p.catch(() => modules.delete(url));
  }
  return p;
}

const encoder = new TextEncoder();

/** Where a text layer draws a range of its characters (`CanvasEngine.textGeometry`), in its own box. */
export interface TextGeometry {
  rects: [x: number, y: number, w: number, h: number][];
  baseline: number | null;
  /** How many lines the layer shows (truncation included). */
  lines: number;
}

/** Whether `ops` are `start` (the same objects), then maybe more. */
const startsWith = (ops: readonly Op[], start: readonly Op[]): boolean => ops === start || (ops.length >= start.length && start.every((op, i) => op === ops[i]));

/** One canvas drawn by the engine. */
export class CanvasEngine {
  private readonly gl: number;
  /** The suggestion's ops as the engine has them. */
  private suggestion: readonly Op[] | null = null;

  constructor(
    private readonly m: EngineModule,
    readonly canvas: HTMLCanvasElement,
  ) {
    // Alpha is required: Skia copies the framebuffer to read it for blend modes.
    const gl = m.GL.createContext(canvas, { majorVersion: 2, minorVersion: 0, alpha: true, depth: false, stencil: true, antialias: false, premultipliedAlpha: true, preserveDrawingBuffer: false });
    if (!gl) throw new EngineError("WebGL 2 isn't available");
    this.gl = gl;
    m.GL.makeContextCurrent(gl);
    this.check(m._vangogh_init_gl(Math.max(1, canvas.width), Math.max(1, canvas.height), 1), "start the engine");
  }

  private check(code: number, what: string): void {
    if (code !== 0) throw new EngineError(`Couldn't ${what}: ${this.m.UTF8ToString(this.m._vangogh_last_error())}`);
  }

  private withString(text: string, f: (ptr: number, len: number) => number, what: string): void {
    const bytes = encoder.encode(text);
    const ptr = this.m._malloc(Math.max(1, bytes.length));
    try {
      this.m.HEAPU8.set(bytes, ptr);
      this.check(f(ptr, bytes.length), what);
    } finally {
      this.m._free(ptr);
    }
  }

  private current(): void {
    this.m.GL.makeContextCurrent(this.gl);
  }

  /** Size the drawing buffer: CSS pixels × device pixel ratio. */
  resize(cssWidth: number, cssHeight: number, dpr: number): void {
    this.current();
    const w = Math.max(1, Math.round(cssWidth * dpr));
    const h = Math.max(1, Math.round(cssHeight * dpr));
    if (this.canvas.width !== w) this.canvas.width = w;
    if (this.canvas.height !== h) this.canvas.height = h;
    this.check(this.m._vangogh_resize(w, h, dpr), "resize the canvas");
  }

  load(doc: Document): void {
    this.current();
    this.suggestion = null; // it goes with the document it was built on
    this.withString(JSON.stringify(doc), (p, l) => this.m._vangogh_load(p, l), "load the document");
  }

  apply(ops: readonly Op[]): void {
    this.current();
    this.withString(JSON.stringify(ops), (p, l) => this.m._vangogh_apply(p, l), "apply a change");
  }

  setPage(id: NodeId): void {
    this.current();
    this.withString(id, (p, l) => this.m._vangogh_set_page(p, l), "switch pages");
  }

  setView(zoom: number, panX: number, panY: number): void {
    this.current();
    this.check(this.m._vangogh_set_view(zoom, panX, panY), "set the view");
  }

  /** Previewed node properties drawn over the document (`{ id: { property: value } }`). */
  setOverrides(overrides: Record<NodeId, Record<string, unknown>>): void {
    this.current();
    this.withString(JSON.stringify(overrides), (p, l) => this.m._vangogh_set_overrides(p, l), "preview a change");
  }

  /**
   * Draw a suggestion's "After" view: the document with `ops` applied; null ends it. Call it again
   * when the ops or the document change. A suggestion can be tens of thousands of ops, so only
   * what is new goes to the engine: ops added since at the end (an agent stages them step by
   * step), or nothing when the document changed where it doesn't matter to them.
   */
  setSuggestion(ops: readonly Op[] | null): void {
    const had = this.suggestion;
    if (!ops && !had) return;
    this.current();
    const more = !!ops && !!had && startsWith(ops, had) && this.m._vangogh_suggestion_current() === 1;
    const send = more ? ops.slice(had.length) : ops;
    this.suggestion = null; // unknown until the engine has taken them
    if (!more || send?.length) this.withString(JSON.stringify(send), (p, l) => this.m._vangogh_set_suggestion(p, l, more ? 1 : 0), "show a suggestion");
    this.suggestion = ops;
  }

  /**
   * Draw the document (or the suggestion shown) with `ops` applied instead (a drag that changes
   * the layer tree); null ends it. Ops that create, delete or move layers rebuild the preview when
   * they change; property sets on existing layers are cheap to send every frame.
   */
  setPreview(ops: readonly Op[] | null): void {
    this.current();
    this.withString(JSON.stringify(ops), (p, l) => this.m._vangogh_set_preview(p, l), "preview a change");
  }

  /** Outline mode: layers as thin outlines. */
  setOutline(on: boolean): void {
    this.current();
    this.check(this.m._vangogh_set_outline(on ? 1 : 0), "switch outline mode");
  }

  /** The editor theme's canvas colour (0–1 channels), drawn where the page has no colour of its own. */
  setCanvasColor(c: { r: number; g: number; b: number }): void {
    this.current();
    const v = (x: number) => Math.round(Math.min(1, Math.max(0, x)) * 255);
    this.check(this.m._vangogh_set_canvas_color(v(c.r), v(c.g), v(c.b)), "set the canvas colour");
  }

  /**
   * The colour space the canvas shows its pixels in: the document's profile (P3.8b). The engine
   * draws colour values as they are, so a Display P3 file's values show as P3 colours. Redraw after.
   */
  setColorProfile(profile: ColorProfile): void {
    const gl = this.m.GL.getContext(this.gl)?.GLctx;
    const space: PredefinedColorSpace = profile === "displayP3" ? "display-p3" : "srgb";
    if (gl && "drawingBufferColorSpace" in gl && gl.drawingBufferColorSpace !== space) gl.drawingBufferColorSpace = space;
  }

  /** Pixel preview: above 100 %, the page's 1× pixels enlarged without smoothing. */
  setPixelPreview(on: boolean): void {
    this.current();
    this.check(this.m._vangogh_set_pixel_preview(on ? 1 : 0), "switch pixel preview");
  }

  /** The view is moving (pan, zoom): heavy pages move a snapshot instead of drawing again. */
  setMotion(on: boolean): void {
    this.current();
    this.check(this.m._vangogh_set_motion(on ? 1 : 0), "set motion");
  }

  /**
   * Draw the page, then read its pixels in a device-pixel rectangle (clamped to the canvas):
   * RGBA with straight alpha, like `ImageData`, `width`×`height` of what was inside the canvas.
   * Null when the rectangle is outside it.
   */
  readPixels(x: number, y: number, w: number, h: number): { width: number; height: number; data: Uint8Array } | null {
    this.current();
    const [x0, y0] = [Math.round(x), Math.round(y)];
    const [x1, y1] = [x0 + Math.round(w), y0 + Math.round(h)];
    const width = Math.min(x1, this.canvas.width) - Math.max(0, x0);
    const height = Math.min(y1, this.canvas.height) - Math.max(0, y0);
    if (width <= 0 || height <= 0) return null;
    const ptr = this.m._vangogh_read_pixels(x0, y0, x1 - x0, y1 - y0);
    if (!ptr) throw new EngineError(`Couldn't read the canvas: ${this.m.UTF8ToString(this.m._vangogh_last_error())}`);
    return { width, height, data: this.m.HEAPU8.slice(ptr, ptr + width * height * 4) };
  }

  /** Blob hashes of image paints on the current page the engine has no pixels for yet. */
  missingImages(): string[] {
    this.current();
    return JSON.parse(this.m.UTF8ToString(this.m._vangogh_missing_images())) as string[];
  }

  /**
   * Where text layer `id` draws its characters `start..end` (UTF-16 offsets), in its own box as
   * drawn now: a box per line they're on (x, y, w, h) and the first line's baseline. Null when `id`
   * isn't a text layer.
   */
  textGeometry(id: NodeId, start: number, end: number): TextGeometry | null {
    this.current();
    let out: TextGeometry | null = null;
    this.withString(
      id,
      (p, l) => {
        out = JSON.parse(this.m.UTF8ToString(this.m._vangogh_text_geometry(p, l, start, end))) as TextGeometry | null;
        return 0;
      },
      "measure text",
    );
    return out;
  }

  /** Hand over a decoded image: `w`×`h` RGBA pixels (unpremultiplied, like `ImageData`). */
  putImage(hash: string, w: number, h: number, rgba: Uint8ClampedArray | Uint8Array): void {
    this.current();
    const ptr = this.m._malloc(rgba.length);
    try {
      this.m.HEAPU8.set(rgba, ptr);
      this.withString(hash, (p, l) => this.m._vangogh_put_image(p, l, w, h, ptr), "load an image");
    } finally {
      this.m._free(ptr);
    }
  }

  /** Drop registrations from the old catalog. Supply the fallback characters already queried in the new one. */
  resetFonts(chars: string): void {
    this.current();
    this.withString(chars, (p, l) => this.m._vangogh_reset_fonts(p, l), "reload fonts");
  }

  /** Faces needed by the page, including previously supplied ones when preparing a new catalog. */
  missingFonts(all = false): UsedFont[] {
    this.current();
    return JSON.parse(this.m.UTF8ToString(this.m._vangogh_missing_fonts(all ? 1 : 0))) as UsedFont[];
  }

  /** Uncovered characters, once per catalog. `all` ignores previously supplied fallbacks. */
  missingChars(all = false): string {
    this.current();
    return JSON.parse(this.m.UTF8ToString(this.m._vangogh_missing_chars(all ? 1 : 0))) as string;
  }

  /**
   * Hand over the font file of `face` (`index`: the face in a .ttc), or null when there is none:
   * then it isn't asked for again until the catalog changes. `fallback`: the script (language
   * tag, `und` for characters without one) to also try it for when other fonts lack a character.
   */
  putFont(face: UsedFont, data: Uint8Array | null, index = 0, fallback = ""): void {
    this.current();
    const len = data?.length ?? 0;
    const ptr = this.m._malloc(Math.max(1, len));
    try {
      if (data) this.m.HEAPU8.set(data, ptr);
      this.withString(
        fallback,
        (fp, fl) => {
          let code = 0;
          this.withString(face.family, (p, l) => (code = this.m._vangogh_put_font(p, l, face.weight, face.italic ? 1 : 0, ptr, len, index, fp, fl)), "load a font");
          return code;
        },
        "load a font",
      );
    } finally {
      this.m._free(ptr);
    }
  }

  /** The engine's memory (its WebAssembly heap), in bytes. */
  get memoryBytes(): number {
    return this.m.HEAPU8.byteLength;
  }

  /** Draw a frame; returns how long it took in milliseconds. */
  frame(): number {
    this.current();
    this.check(this.m._vangogh_frame(), "draw");
    return this.m._vangogh_stats();
  }
}
