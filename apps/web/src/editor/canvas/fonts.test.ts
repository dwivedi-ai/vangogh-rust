import type { TextData, UsedFont } from "@vangogh/engine";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CanvasFonts } from "./fonts";

const face = { family: "Example", weight: 400, italic: false };
const catalog = (revision: string, installed = true) => ({
  revision,
  families: installed ? [{ family: "EXAMPLE", styles: [], bundled: false }] : [],
});

function canvas(chars = "") {
  const loader = new CanvasFonts();
  const draw = vi.fn();
  let asked = false;
  let given = false;
  const engine = {
    missingFonts: (all = false) => all || !given ? [face] : [],
    missingChars: (all = false) => {
      if (all) return chars;
      if (asked) return "";
      asked = true;
      return chars;
    },
    resetFonts: vi.fn((text: string) => {
      given = false;
      asked = !!text;
    }),
    putFont: vi.fn((_: UsedFont, bytes: Uint8Array | null, _index?: number, locale?: string) => {
      if (bytes?.[0] === 0) throw new Error("malformed font");
      if (!locale) given = true;
    }),
  };
  return { loader, engine, draw, sync: (data?: ReturnType<typeof catalog>) => loader.sync({ engine, draw, catalog: data }) };
}

afterEach(() => vi.unstubAllGlobals());

describe("shared canvas fonts", () => {
  it("revisits absent faces after installation and discards them on removal", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("B")));
    const { engine, draw, sync } = canvas();
    await sync(catalog("a", false));
    await sync(catalog("a", false));
    expect(fetch).not.toHaveBeenCalled();
    expect(engine.putFont).toHaveBeenCalledExactlyOnceWith(face, null, undefined, "");
    await sync(catalog("b"));
    await sync(catalog("b"));
    expect(engine.putFont).toHaveBeenLastCalledWith(face, new Uint8Array([66]), 0, "");
    await sync(catalog("c", false));
    expect(engine.putFont).toHaveBeenLastCalledWith(face, null, undefined, "");
    expect(engine.resetFonts).toHaveBeenCalledTimes(2);
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(draw).toHaveBeenCalledTimes(3);
  });

  it("renders before catalog warmup, stages replacements, and skips superseded revisions", async () => {
    let release!: (value: Response) => void;
    const slow = new Promise<Response>((resolve) => { release = resolve; });
    const get = vi.fn().mockResolvedValueOnce(new Response("A")).mockReturnValueOnce(slow).mockResolvedValueOnce(new Response("C"));
    vi.stubGlobal("fetch", get);
    const { engine, draw, sync } = canvas();
    await sync();
    expect(engine.putFont).toHaveBeenLastCalledWith(face, new Uint8Array([65]), 0, "");
    const loading = sync(catalog("b"));
    void sync(catalog("c"));
    expect(engine.resetFonts).not.toHaveBeenCalled();
    expect(draw).toHaveBeenCalledTimes(1);
    release(new Response("B"));
    await loading;
    expect(get.mock.calls.map(([url]) => new URL(url, "http://localhost").searchParams.get("revision"))).toEqual([null, "b", "c"]);
    expect(engine.putFont).toHaveBeenCalledTimes(2);
    expect(engine.putFont).toHaveBeenLastCalledWith(face, new Uint8Array([67]), 0, "");
    expect(engine.resetFonts).toHaveBeenCalledTimes(1);
    expect(draw).toHaveBeenCalledTimes(2);
  });

  it("keeps transport and registration errors retryable", async () => {
    const get = vi.fn().mockResolvedValueOnce(new Response(null, { status: 503 }))
      .mockResolvedValueOnce(new Response(null, { status: 200 }))
      .mockResolvedValueOnce(new Response(new Uint8Array([0]))).mockResolvedValueOnce(new Response("A"));
    vi.stubGlobal("fetch", get);
    const { engine, sync, loader } = canvas();
    for (let i = 0; i < 5; i++) {
      await sync(catalog("a"));
      expect(loader.needsRetry).toBe(i < 3);
    }
    expect(get).toHaveBeenCalledTimes(4);
    expect(engine.putFont).toHaveBeenLastCalledWith(face, new Uint8Array([65]), 0, "");
  });

  it("stops retrying after switching to a page without the failed face", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(null, { status: 503 })));
    const { engine, loader, sync } = canvas();
    await sync(catalog("a"));
    expect(loader.needsRetry).toBe(true);
    engine.missingFonts = () => [];
    await sync(catalog("a"));
    expect(loader.needsRetry).toBe(false);
  });

  it("does not let a stalled download block the next catalog", async () => {
    const aborted = vi.fn();
    const get = vi.fn().mockImplementationOnce((_: string, init?: RequestInit) =>
      new Promise<Response>((_, reject) => init?.signal?.addEventListener("abort", () => {
        aborted();
        reject(new Error("aborted"));
      }))).mockResolvedValueOnce(new Response("B"));
    vi.stubGlobal("fetch", get);
    const { engine, sync } = canvas();
    const loading = sync(catalog("a"));
    void sync(catalog("a"));
    expect(aborted).not.toHaveBeenCalled();
    void sync(catalog("b"));
    expect(aborted).toHaveBeenCalledOnce();
    await loading;
    expect(get).toHaveBeenCalledTimes(2);
    expect(engine.putFont).toHaveBeenCalledExactlyOnceWith(face, new Uint8Array([66]), 0, "");
  });

  it("supplies only managed faces to the DOM at the requested style and releases them on removal", async ({ onTestFinished }) => {
    const dom = new Set();
    Object.defineProperty(document, "fonts", { value: dom, configurable: true });
    onTestFinished(() => { Reflect.deleteProperty(document, "fonts"); });
    vi.stubGlobal("FontFace", class {
      constructor(readonly family: string, readonly bytes: Uint8Array, readonly options: FontFaceDescriptors) {}
      async load() { return this; }
    });
    const get = vi.fn().mockResolvedValueOnce(new Response("A"))
      .mockResolvedValueOnce(new Response("B", { headers: { "x-font-managed": "true" } }))
      .mockResolvedValueOnce(new Response("C", { headers: { "x-font-managed": "true" } }));
    vi.stubGlobal("fetch", get);
    const { engine, sync } = canvas();
    engine.missingFonts = () => [{ ...face, weight: 725, italic: true }];
    await sync(catalog("system"));
    expect(dom.size).toBe(0);
    await sync(catalog("managed"));
    expect([...dom]).toMatchObject([{ family: face.family, bytes: new Uint8Array([66]), options: { weight: "725", style: "italic" } }]);
    await sync(catalog("replacement"));
    expect([...dom]).toMatchObject([{ bytes: new Uint8Array([67]) }]);
    await sync(catalog("removed", false));
    expect(dom.size).toBe(0);
    expect(get).toHaveBeenCalledTimes(3);
  });

  it("prepares uncommitted styles and the caret's next face without rescanning the page", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("A", { headers: { "x-font-managed": "true" } })));
    const { engine, draw, loader } = canvas();
    const missing = vi.fn(() => []);
    engine.missingFonts = missing;
    const model: TextData = {
      characters: "abc", fontFamily: "System", fontWeight: 600, fontSize: 16, letterSpacing: 0, align: "left", resize: "autoWidth",
      runs: [{ start: 0, end: 1, style: { fontFamily: face.family } }, { start: 2, end: 3, style: { fontFamily: face.family } }],
    };
    const data = { revision: "one", families: [
      { family: "System", styles: [], bundled: false },
      { family: "EXAMPLE", styles: [], bundled: false, managed: true },
    ] };
    const request = {
      engine, draw, catalog: data, editOnly: true, editing: { model, selection: { start: 1, end: 1 }, pending: { italic: true } },
    };
    await loader.sync(request);
    await loader.sync(request);
    expect(missing).not.toHaveBeenCalled();
    expect(engine.putFont.mock.calls.map(([face]) => face)).toEqual([
      { ...face, weight: 600 }, { ...face, weight: 600, italic: true },
    ]);
    expect(fetch).toHaveBeenCalledTimes(2);
    await loader.sync({ ...request, catalog: { ...data, revision: "two" } });
    expect(missing).toHaveBeenCalledExactlyOnceWith(true);
    expect(fetch).toHaveBeenCalledTimes(4);
  });

  it("does not drop a queued page scan or an outstanding retry while typing", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(null, { status: 503 })));
    const { engine, draw, loader } = canvas("م");
    const request = { engine, draw, catalog: catalog("one") };
    const pending = loader.sync(request);
    void loader.sync(request);
    void loader.sync({ ...request, editOnly: true });
    await pending;
    expect(fetch).toHaveBeenCalledTimes(4); // The face and the missing character, twice.
    await loader.sync({ ...request, editOnly: true });
    expect(fetch).toHaveBeenCalledTimes(4);
    expect(loader.needsRetry).toBe(true);
    await loader.sync(request);
    expect(fetch).toHaveBeenCalledTimes(6);
  });

  it("rechecks fallback coverage and shares bytes between explicit and fallback registrations", async () => {
    const get = vi.fn(async (url: string) => url.includes("/fallback?")
      ? Response.json([{ ...face, locale: "ar" }, { ...face, locale: "hi" }])
      : new Response("A"));
    vi.stubGlobal("fetch", get);
    const { engine, sync } = canvas("مक");
    await sync(catalog("a"));
    await sync(catalog("b"));
    await sync(catalog("b"));
    expect(engine.resetFonts).toHaveBeenCalledExactlyOnceWith("مक");
    expect(engine.putFont.mock.calls.map((args) => args[3])).toEqual(["", "ar", "hi", "", "ar", "hi"]);
    expect(get).toHaveBeenCalledTimes(4);
  });
});
