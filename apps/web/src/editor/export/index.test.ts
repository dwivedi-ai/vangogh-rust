import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "../../api";
import * as fileSync from "../doc/useFileSync";
import type { FileSession } from "../doc/session";
import { cssText, exportFileName, exportLayer, imageDataUri, inlineImages, layerToSvg, layersToSvg, paintOrder, selectionPng } from "./index";
import { scene } from "../doc/test-utils";

const solid = (r: number, g: number, b: number) => [{ type: "solid" as const, color: { r, g, b, a: 1 }, opacity: 1, visible: true }];

describe("layersToSvg (copy as PNG/SVG)", () => {
  const doc = scene({
    a: ["rectangle", { x: 10, y: 10, w: 20, h: 20, fills: solid(1, 0, 0) }],
    f: ["frame", { x: 100, y: 0, w: 50, h: 50, children: { b: ["rectangle", { x: 5, y: 5, w: 10, h: 10, fills: solid(0, 1, 0) }] } }],
  });

  it("frames several layers in their combined bounds", () => {
    const { svg, width, height } = layersToSvg(doc, ["a", "b"]);
    // a: [10,30]×[10,30]; b (inside f at 100,0): [105,115]×[5,15] → union 105 × 25 from (10, 5).
    expect([width, height]).toEqual([105, 25]);
    expect(svg).toContain("translate(0 5)"); // a, shifted by (−10, −5)
    expect(svg).toContain("translate(95 0)"); // b's world position, shifted
  });

  it("sizes exports by Rust's rule, so PNG/SVG match the PDF (H1 W14 = D6, R15)", () => {
    const shadow = (y: number, blur: number) => ({ type: "dropShadow" as const, color: { r: 0, g: 0, b: 0, a: 0.5 }, x: 0, y, blur, spread: 0, visible: true });
    const outside = { align: "outside" as const, dashes: [], join: "miter" as const, cap: "none" as const };
    // Rust's golden case (vangogh-render tests/golden.rs): an unclipped frame ⊃ group ⊃ a rect with a
    // 10 px outside stroke and a 20 px shadow (reach 32), plus a hidden layer far away.
    const d = scene({
      open: ["frame", { w: 100, h: 100, clipsContent: false, children: {
        g: ["group", { w: 100, h: 100, children: { r: ["rectangle", { w: 100, h: 100, fills: solid(1, 0, 0), strokes: solid(0, 0, 0), strokeWeight: 10, strokeStyle: outside, effects: [shadow(0, 20)] }] } }],
        hidden: ["rectangle", { x: 500, visible: false }],
      } }],
      s: ["rectangle", { x: 300, w: 100, h: 100, effects: [shadow(4, 8)] }],
      i: ["rectangle", { x: 500, w: 100, h: 100, effects: [{ ...shadow(4, 8), type: "innerShadow" }] }],
    });
    expect(layerToSvg(d, "r")).toMatchObject({ width: 164, height: 164 });
    // Was: the group's and frame's own box (100 × 100), cutting off the stroke and shadow.
    expect(layerToSvg(d, "g")).toMatchObject({ width: 164, height: 164 });
    expect(layerToSvg(d, "open")).toMatchObject({ width: 164, height: 164 });
    expect(layerToSvg(d, "s").width).toBe(136); // 4 + 8 × 1.5 + 2 = 18 per side (was 16)
    expect(layerToSvg(d, "i").width).toBe(100); // inner shadows stay inside (was 132)
  });

  it("orders layers bottom-first like the canvas, whatever the selection order", () => {
    expect(paintOrder(doc, ["b", "a"])).toEqual(["a", "b"]);
    expect(paintOrder(doc, ["f", "a"])).toEqual(["a", "f"]);
  });
});

describe("layerToSvg", () => {
  it("quotes the family in CSS and escapes the resulting XHTML attribute", () => {
    const doc = scene({
      t: ["text", { w: 90, h: 20, fills: solid(0, 0, 0), text: {
        characters: "Label", fontFamily: 'A" & <B>\\C\n9', fontSize: 16, fontWeight: 400, letterSpacing: 0, align: "left", resize: "autoWidth",
      } }],
    });
    const { svg } = layerToSvg(doc, "t");
    expect(svg).toContain("font-family:&quot;A\\&quot; &amp; &lt;B&gt;\\\\C\\a 9&quot;, &quot;Geist&quot;, system-ui, sans-serif");
  });

  it("draws a frame and its contents at the origin, clipped, in paint order", () => {
    const doc = scene({
      f: ["frame", { x: 100, y: 50, w: 200, h: 120, fills: solid(1, 1, 1), children: {
        r: ["rectangle", { x: 10, y: 20, w: 50, h: 30, fills: solid(0, 0, 1), cornerRadius: 8 }],
        hidden: ["rectangle", { visible: false, fills: solid(1, 0, 0) }],
        t: ["text", { x: 10, y: 60, w: 80, h: 20, fills: solid(0, 0, 0), text: { characters: "Hi <you>", fontFamily: "Geist", fontSize: 16, fontWeight: 600, letterSpacing: 0, align: "left", resize: "autoWidth" } }],
      } }],
    });
    const { svg, width, height } = layerToSvg(doc, "f");
    expect([width, height]).toEqual([200, 120]);
    expect(svg.startsWith('<svg xmlns="http://www.w3.org/2000/svg" width="200" height="120"')).toBe(true);
    expect(svg).not.toContain("translate(100 50)"); // moved to the origin
    expect(svg).toContain('<clipPath id="clip-f">');
    // The fill is inside the clip, which isolates its group: blend modes blend with it (P3.X1 "blend").
    expect(svg.indexOf('clip-path="url(#clip-f)"')).toBeLessThan(svg.indexOf("rgb(255 255 255)"));
    expect(svg).toContain('translate(10 20)');
    expect(svg).toContain('rx="8" fill="rgb(0 0 255)"');
    expect(svg).not.toContain("rgb(255 0 0)"); // hidden layers aren't exported
    expect(svg).toContain("Hi &lt;you&gt;");
    expect(svg).toContain("font-weight:600");
    expect(svg.indexOf("rgb(0 0 255)")).toBeLessThan(svg.indexOf("Hi &lt;you&gt;"));
  });
});

describe("export helpers", () => {
  it("names files like Figma", () => {
    expect(exportFileName("Card", { scale: 1, format: "png", suffix: "" })).toBe("Card.png");
    expect(exportFileName("Card", { scale: 2, format: "png", suffix: "-dark" })).toBe("Card-dark@2x.png");
    expect(exportFileName("a/b", { scale: 3, format: "svg", suffix: "" })).toBe("a-b.svg");
  });

  it("turns style objects into CSS text", () => {
    expect(cssText({ fontSize: 16, fontWeight: 600, lineHeight: 1.2, color: "red", width: undefined })).toBe("font-size:16px;font-weight:600;line-height:1.2;color:red");
  });
});

describe("vector export (P3.1)", () => {
  const z = { x: 0, y: 0 };
  const tri = {
    vertices: [{ x: 0, y: 0 }, { x: 20, y: 0 }, { x: 20, y: 10 }],
    segments: [
      { start: 0, end: 1, tangentStart: z, tangentEnd: z },
      { start: 1, end: 2, tangentStart: z, tangentEnd: z },
      { start: 2, end: 0, tangentStart: z, tangentEnd: z },
    ],
    regions: [{ windingRule: "evenodd" as const, loops: [[0, 1, 2]] }],
  };

  it("draws the fill area and a centered stroke along the segments, stretched to the layer's size", () => {
    const doc = scene({
      v: ["vector", { x: 5, y: 5, w: 40, h: 10, vector: tri, fills: solid(1, 0, 0), strokes: solid(0, 0, 0), strokeWeight: 2 }],
    });
    const { svg, width } = layerToSvg(doc, "v");
    // Stretched 2× horizontally (network 20 wide, layer 40 wide).
    expect(svg).toContain('d="M0 0 L40 0 L40 10 Z" fill-rule="evenodd" clip-rule="evenodd" fill="rgb(255 0 0)"');
    expect(svg).toMatch(/<path d="M0 0 L40 0 L40 10 Z" fill="none" stroke-width="2"/);
    // Centered strokes reach half their weight past the box.
    expect(width).toBe(42);
  });
});

describe("native image export (P1.8.3)", () => {
  afterEach(() => vi.restoreAllMocks());

  it("sends PNG/JPG to the server's renderer once this client's edits have reached it", async () => {
    const doc = scene({ a: ["rectangle", { w: 10, h: 10 }], f: ["frame", { x: 50, w: 20, h: 20 }] });
    const order: string[] = [];
    const session = { fileId: "f1", whenIdle: () => (order.push("idle"), Promise.resolve()) } as unknown as FileSession;
    vi.spyOn(fileSync, "activeSession").mockReturnValue(session);
    const image = vi.spyOn(api, "exportImage").mockImplementation(async (...args) => (order.push("export"), new Blob([JSON.stringify(args)])));
    const jpg = await exportLayer(doc, "a", { format: "jpg", scale: 2, suffix: "" });
    expect(jpg.name).toBe("a@2x.jpg");
    expect(image).toHaveBeenLastCalledWith("f1", ["a"], "jpg", 2);
    expect(order).toEqual(["idle", "export"]);
    // Copy as PNG: the selection drawn together, bottom first, at 2x.
    await selectionPng(doc, ["f", "a"]);
    expect(image).toHaveBeenLastCalledWith("f1", ["a", "f"], "png", 2);
    const pdf = vi.spyOn(api, "exportPdf").mockImplementation(async () => (order.push("pdf"), new Blob()));
    await exportLayer(doc, "f", { format: "pdf", scale: 1, suffix: "" });
    expect(pdf).toHaveBeenCalledWith("f1", ["f"], "f");
    expect(order).toEqual(["idle", "export", "idle", "export", "idle", "pdf"]);
    // SVG stays in the browser.
    const svg = await exportLayer(doc, "a", { format: "svg", scale: 1, suffix: "" });
    expect(await svg.blob.text()).toMatch(/^<svg/);
    expect(image).toHaveBeenCalledTimes(2);
  });

  it("needs an open file", async () => {
    vi.spyOn(fileSync, "activeSession").mockReturnValue(null);
    await expect(exportLayer(scene({ a: ["rectangle", {}] }), "a", { format: "png", scale: 1, suffix: "" })).rejects.toThrow("open file");
  });
});

describe("SVG image inlining (W21)", () => {
  afterEach(() => vi.unstubAllGlobals());
  const url = (n: number) => `/api/files/f/blobs/${n.toString(16).padStart(64, "0")}`;

  it("inlines images, doesn't keep failures and evicts the least recently used", async () => {
    const calls: string[] = [];
    let fail = true;
    vi.stubGlobal("fetch", async (u: string) => {
      calls.push(u);
      // The DOM's Blob (FileReader in the test environment rejects Node's).
      return fail && u === url(1) ? { ok: false, status: 404 } : { ok: true, blob: async () => new Blob(["x"], { type: "image/png" }) };
    });
    // A missing revision blocks the file instead of leaking local server links.
    // It isn't cached. The next export fetches it again.
    await expect(inlineImages(`<image href="${url(1)}"/>`)).rejects.toThrow("original revision");
    fail = false;
    expect(await inlineImages(`<image href="${url(1)}"/>`)).toMatch(/href="data:image\/png;base64,/);
    expect(calls.filter((c) => c === url(1))).toHaveLength(2);
    // Cached once fetched.
    await imageDataUri(url(1));
    expect(calls.filter((c) => c === url(1))).toHaveLength(2);
    // Bounded: 32 newer images push out the oldest (1), but a used one stays.
    await imageDataUri(url(2));
    for (let i = 3; i < 34; i++) {
      await imageDataUri(url(i));
      if (i === 20) await imageDataUri(url(2));
    }
    calls.length = 0;
    await imageDataUri(url(2));
    await imageDataUri(url(1));
    expect(calls).toEqual([url(1)]);
  });

  it("inlines historical revisions without changing text that resembles a project URL", async () => {
    const historical = url(7).replace("/blobs/", "/versions/version-id/images/");
    const fetch = vi.fn(async () => ({ ok: true, blob: async () => new Blob(["x"], { type: "image/png" }) }));
    vi.stubGlobal("fetch", fetch);
    const svg = await inlineImages(`<text>${url(7)}</text><image href="${historical}"/><image href="${historical}"/>`);
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(fetch).toHaveBeenCalledWith(historical);
    expect(svg).toContain(`<text>${url(7)}</text>`);
    expect(svg.match(/href="data:image\/png;base64,/g)).toHaveLength(2);
    expect(svg).not.toContain(historical);
  });
});
