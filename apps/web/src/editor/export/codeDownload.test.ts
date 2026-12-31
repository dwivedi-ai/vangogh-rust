import { afterEach, describe, expect, it, vi } from "vitest";
import type { GeneratedCode } from "@vangogh/engine";
import { codeDownload } from "./codeDownload";

/** The names and contents of a stored zip's entries (local headers, in order). */
async function entries(blob: Blob) {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  const view = new DataView(bytes.buffer);
  const out: [string, string][] = [];
  for (let at = 0; view.getUint32(at, true) === 0x04034b50; ) {
    const size = view.getUint32(at + 18, true);
    const nameLen = view.getUint16(at + 26, true);
    const extra = view.getUint16(at + 28, true);
    const name = new TextDecoder().decode(bytes.slice(at + 30, at + 30 + nameLen));
    const start = at + 30 + nameLen + extra;
    out.push([name, new TextDecoder().decode(bytes.slice(start, start + size))]);
    at = start + size;
  }
  return out;
}

const hash = "ab".repeat(32);
const code = (assets: GeneratedCode["assets"]): GeneratedCode => ({
  target: "react",
  files: [{ path: "Card.tsx", contents: "tsx" }, { path: "Card.module.css", contents: "css" }],
  assets,
});

describe("code download", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("zips the code with its images and fonts at the paths the code uses", async () => {
    vi.stubGlobal("fetch", vi.fn(async (url: string) => new Response(url.includes("/blobs/") ? "PNG" : "FONT")));
    const out = await codeDownload("f 1", code([
      { path: `assets/${hash}.png`, source: { kind: "image", hash } },
      { path: "fonts/Geist-Variable.ttf", source: { kind: "font", family: "Geist", weight: 400, italic: false } },
    ]));
    expect(out.name).toBe("Card.zip");
    expect(await entries(out.blob)).toEqual([
      ["Card.tsx", "tsx"],
      ["Card.module.css", "css"],
      [`assets/${hash}.png`, "PNG"],
      ["fonts/Geist-Variable.ttf", "FONT"],
    ]);
    expect(fetch).toHaveBeenCalledWith(`/api/files/f%201/blobs/${hash}`);
    expect(fetch).toHaveBeenCalledWith("/api/fonts/file?family=Geist&weight=400&italic=false&optional=true");
  });

  it("saves a lone file as it is", async () => {
    const one: GeneratedCode = { target: "html", files: [{ path: "card.html", contents: "<p>" }], assets: [] };
    const out = await codeDownload("f", one);
    expect(out.name).toBe("card.html");
    expect(await out.blob.text()).toBe("<p>");
  });

  it("fails, naming what is missing, rather than leave a file out", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(null, { status: 404 })));
    const font = { path: "fonts/A.ttf", source: { kind: "font" as const, family: "Brand", weight: 400, italic: false } };
    await expect(codeDownload("f", code([font]))).rejects.toThrow('Font "Brand" is no longer installed');
    const image = { path: "assets/x.png", source: { kind: "image" as const, hash } };
    await expect(codeDownload("f", code([image]))).rejects.toThrow("couldn't be read (404)");
  });
});
