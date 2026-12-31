import { describe, expect, it } from "vitest";
import type { Op } from "./generated";
import { CanvasEngine, type EngineModule } from "./wasm";

/** A stand-in for the Emscripten module: records calls, reads strings out of its heap. */
function fakeModule(fail?: string) {
  const heap = new Uint8Array(1 << 16);
  let next = 8;
  const calls: [string, ...unknown[]][] = [];
  const text = (p: number, l: number) => new TextDecoder().decode(heap.subarray(p, p + l));
  const err = new TextEncoder().encode("bad json\0");
  heap.set(err, 4096);
  const ret = (name: string) => (name === fail ? -1 : 0);
  const m: EngineModule = {
    HEAPU8: heap,
    GL: {
      createContext: (_c, attrs) => (calls.push(["createContext", attrs]), 7),
      makeContextCurrent: () => true,
      getContext: () => null,
    },
    UTF8ToString: (p) => new TextDecoder().decode(heap.subarray(p, heap.indexOf(0, p))),
    _malloc: (n) => {
      const p = next;
      next += n;
      return p;
    },
    _free: () => {},
    _vangogh_init_gl: (w, h) => (calls.push(["init", w, h]), ret("init")),
    _vangogh_resize: (w, h, dpr) => (calls.push(["resize", w, h, dpr]), 0),
    _vangogh_load: (p, l) => (calls.push(["load", text(p, l)]), ret("load")),
    _vangogh_apply: (p, l) => (calls.push(["apply", text(p, l)]), ret("apply")),
    _vangogh_set_page: (p, l) => (calls.push(["page", text(p, l)]), 0),
    _vangogh_set_view: (z, x, y) => (calls.push(["view", z, x, y]), 0),
    _vangogh_set_overrides: (p, l) => (calls.push(["overrides", text(p, l)]), 0),
    _vangogh_set_suggestion: (p, l, more) => (calls.push(["suggestion", text(p, l), more]), ret("suggestion")),
    _vangogh_suggestion_current: () => 1,
    _vangogh_set_preview: (p, l) => (calls.push(["preview", text(p, l)]), 0),
    _vangogh_set_outline: (on) => (calls.push(["outline", on]), 0),
    _vangogh_set_canvas_color: (r, g, b) => (calls.push(["canvas", r, g, b]), 0),
    _vangogh_set_pixel_preview: (on) => (calls.push(["pixelPreview", on]), 0),
    _vangogh_set_motion: (on) => (calls.push(["motion", on]), 0),
    _vangogh_read_pixels: (x, y, w, h) => {
      calls.push(["read", x, y, w, h]);
      if (x >= 400) return 0;
      heap.set([9, 8, 7, 255, 6, 5, 4, 255], 12288);
      return 12288;
    },
    _vangogh_frame: () => 0,
    _vangogh_last_error: () => 4096,
    _vangogh_stats: () => 1.5,
    _vangogh_put_image: (p, l, w, h) => (calls.push(["image", text(p, l), w, h]), 0),
    _vangogh_missing_images: () => {
      const s = new TextEncoder().encode('["aa"]\0');
      heap.set(s, 8192);
      return 8192;
    },
    _vangogh_text_geometry: (p, l, start, end) => {
      calls.push(["geometry", text(p, l), start, end]);
      heap.set(new TextEncoder().encode('{"rects":[[1,2,30,24]],"baseline":19}\0'), 9800);
      return 9800;
    },
    _vangogh_put_font: (p, l, w, it, d, dl, idx, fp, fl) => (calls.push(["font", text(p, l), w, it, [...heap.subarray(d, d + dl)], idx, text(fp, fl)]), 0),
    _vangogh_reset_fonts: (p, l) => (calls.push(["reset fonts", text(p, l)]), 0),
    _vangogh_missing_fonts: (all) => {
      calls.push(["need fonts", all]);
      heap.set(new TextEncoder().encode('[{"family":"Inter","weight":700,"italic":false}]\0'), 9000);
      return 9000;
    },
    _vangogh_missing_chars: (all) => {
      calls.push(["need chars", all]);
      heap.set(new TextEncoder().encode('"\u0628"\0'), 9500);
      return 9500;
    },
  };
  return { m, calls };
}

const canvas = () => ({ width: 300, height: 150 }) as HTMLCanvasElement;

describe("CanvasEngine", () => {
  it("creates a WebGL2 context with alpha and passes JSON through the heap", () => {
    const { m, calls } = fakeModule();
    const e = new CanvasEngine(m, canvas());
    expect(calls[0]).toEqual(["createContext", expect.objectContaining({ majorVersion: 2, alpha: true, stencil: true })]);
    e.resize(200, 100, 2);
    expect(e.canvas.width).toBe(400);
    e.apply([{ type: "delete", id: "1:2" } as never]);
    e.setPage("0:1");
    e.setOverrides({ "1:1": { opacity: 0.5 } });
    expect(calls.find((c) => c[0] === "apply")?.[1]).toBe('[{"type":"delete","id":"1:2"}]');
    expect(calls.find((c) => c[0] === "page")?.[1]).toBe("0:1");
    expect(calls.find((c) => c[0] === "overrides")?.[1]).toBe('{"1:1":{"opacity":0.5}}');
    expect(e.missingImages()).toEqual(["aa"]);
    expect(e.textGeometry("1:3", 2, 5)).toEqual({ rects: [[1, 2, 30, 24]], baseline: 19 });
    expect(calls.find((c) => c[0] === "geometry")).toEqual(["geometry", "1:3", 2, 5]);
    e.putImage("aa", 1, 1, new Uint8Array([1, 2, 3, 4]));
    expect(calls.find((c) => c[0] === "image")).toEqual(["image", "aa", 1, 1]);
    expect(e.frame()).toBe(1.5);
    // Fonts: what the page lacks, handed over (or none: an empty file).
    expect(e.missingFonts()).toEqual([{ family: "Inter", weight: 700, italic: false }]);
    expect(e.missingChars()).toBe("ب");
    e.missingFonts(true);
    e.missingChars(true);
    e.resetFonts("ب😀");
    expect(calls.slice(-5)).toEqual([["need fonts", 0], ["need chars", 0], ["need fonts", 1], ["need chars", 1], ["reset fonts", "ب😀"]]);
    e.putFont({ family: "Noto Sans Arabic", weight: 700, italic: true }, new Uint8Array([1, 2, 3]), 2, "ar");
    e.putFont({ family: "Gone", weight: 400, italic: false }, null);
    expect(calls.filter((c) => c[0] === "font")).toEqual([
      ["font", "Noto Sans Arabic", 700, 1, [1, 2, 3], 2, "ar"],
      ["font", "Gone", 400, 0, [], 0, ""],
    ]);
    e.setPreview([{ op: "delete", id: "1:2" }]);
    e.setPreview(null);
    expect(calls.filter((c) => c[0] === "preview").map((c) => c[1])).toEqual(['[{"op":"delete","id":"1:2"}]', "null"]);
    e.setOutline(true);
    e.setPixelPreview(false);
    e.setMotion(true);
    expect(calls.filter((c) => ["outline", "pixelPreview", "motion"].includes(c[0]))).toEqual([["outline", 1], ["pixelPreview", 0], ["motion", 1]]);
    // Pixels come back as RGBA of the part inside the canvas (400 device px wide now).
    const px = e.readPixels(399, 0, 4, 1);
    expect(calls.at(-1)).toEqual(["read", 399, 0, 4, 1]);
    expect(px && { width: px.width, height: px.height, data: [...px.data] }).toEqual({ width: 1, height: 1, data: [9, 8, 7, 255] });
    const reads = calls.filter((c) => c[0] === "read").length;
    expect(e.readPixels(400, 0, 1, 1)).toBeNull(); // outside the canvas: the engine isn't asked
    expect(calls.filter((c) => c[0] === "read").length).toBe(reads);
    // An engine failure is an error, not "nothing there".
    expect(() => e.readPixels(10, 0, 401, 1)).not.toThrow();
    m._vangogh_read_pixels = () => 0;
    expect(() => e.readPixels(0, 0, 1, 1)).toThrow("Couldn't read the canvas: bad json");
  });

  it("sends the engine only what is new in a suggestion, and all of it when the engine's is out of date", () => {
    const { m, calls } = fakeModule();
    const e = new CanvasEngine(m, canvas());
    const sent = () => calls.splice(0).filter((c) => c[0] === "suggestion").map((c) => [JSON.parse(c[1] as string)?.map((o: { id: string }) => o.id) ?? null, c[2]]);
    const [a, b, c] = ["1:1", "1:2", "1:3"].map((id): Op => ({ op: "delete", id })) as [Op, Op, Op];
    e.setSuggestion(null);
    expect(sent()).toEqual([]); // there was none
    e.setSuggestion([a]);
    expect(sent()).toEqual([[["1:1"], 0]]);
    // An agent staged more; then the document changed elsewhere: the same ops, in a new list.
    e.setSuggestion([a, b]);
    e.setSuggestion([a, b]);
    expect(sent()).toEqual([[["1:2"], 1]]);
    // The document changed under it.
    m._vangogh_suggestion_current = () => 0;
    e.setSuggestion([a, b, c]);
    expect(sent()).toEqual([[["1:1", "1:2", "1:3"], 0]]);
    m._vangogh_suggestion_current = () => 1;
    // Another suggestion, fewer ops (a part was accepted), none, and one over a document loaded again.
    e.setSuggestion([a, c]);
    e.setSuggestion([a]);
    e.setSuggestion(null);
    e.setSuggestion([a]);
    e.load({ format: "vangogh/0", nodes: {} } as never);
    e.setSuggestion([a]);
    expect(sent()).toEqual([[["1:1", "1:3"], 0], [["1:1"], 0], [null, 0], [["1:1"], 0], [["1:1"], 0]]);
    // One the engine couldn't take is sent whole the next time.
    const take = m._vangogh_set_suggestion;
    m._vangogh_set_suggestion = () => -1;
    expect(() => e.setSuggestion([a, b])).toThrow("Couldn't show a suggestion");
    m._vangogh_set_suggestion = take;
    e.setSuggestion([a, b]);
    expect(sent()).toEqual([[["1:1", "1:2"], 0]]);
  });

  it("turns engine failures into errors with the engine's message", () => {
    const { m } = fakeModule("apply");
    const e = new CanvasEngine(m, canvas());
    expect(() => e.apply([])).toThrow("Couldn't apply a change: bad json");
  });
});
