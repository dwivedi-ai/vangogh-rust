import { describe, expect, it } from "vitest";
import { imageFiles, readyHashes, type ComposerImage } from "./composerImages";

const img = (over: Partial<ComposerImage>): ComposerImage => ({ key: "k", name: "a.png", url: "blob:x", hash: null, failed: false, ...over });

describe("composer images (P2.2.2)", () => {
  it("takes the image files of a paste or drop, nothing else", () => {
    const png = new File(["x"], "a.png", { type: "image/png" });
    const svg = new File(["<svg/>"], "b.svg", { type: "image/svg+xml" });
    const txt = new File(["hi"], "c.txt", { type: "text/plain" });
    const fake = (files: File[]) => ({ items: [], files } as unknown as DataTransfer);
    expect(imageFiles(fake([png, svg, txt]))).toEqual([png]);
    expect(imageFiles(null)).toEqual([]);
  });

  it("is ready to send once every attached image has uploaded; failed ones are left out", () => {
    expect(readyHashes([])).toEqual([]);
    expect(readyHashes([img({ hash: "h1" }), img({ key: "b", hash: null })])).toBeNull();
    expect(readyHashes([img({ hash: "h1" }), img({ key: "b", failed: true })])).toEqual(["h1"]);
  });
});
