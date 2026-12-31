import { describe, expect, it } from "vitest";
import { crc32, makeZip, uniqueNames } from "./zip";

describe("zip", () => {
  it("computes CRC-32 like zlib", () => {
    expect(crc32(new TextEncoder().encode("The quick brown fox jumps over the lazy dog"))).toBe(0x414fa339);
    expect(crc32(new Uint8Array())).toBe(0);
  });

  it("dedupes names before the extension", () => {
    expect(uniqueNames(["a.png", "a.png", "b", "b", "a.png"])).toEqual(["a.png", "a 2.png", "b", "b 2", "a 3.png"]);
  });

  it("writes a valid stored archive", async () => {
    const data = new TextEncoder().encode("hello");
    const blob = makeZip([{ name: "Card@2x.png", data }, { name: "Card@2x.png", data }], new Date(2026, 9, 8, 12, 0, 0));
    const bytes = new Uint8Array(await blob.arrayBuffer());
    const view = new DataView(bytes.buffer);
    expect(view.getUint32(0, true)).toBe(0x04034b50);
    expect(new TextDecoder().decode(bytes.slice(30, 41))).toBe("Card@2x.png");
    const end = bytes.length - 22;
    expect(view.getUint32(end, true)).toBe(0x06054b50);
    expect(view.getUint16(end + 10, true)).toBe(2);
    // The central directory points at both entries; the second name was deduped.
    const cd = view.getUint32(end + 16, true);
    expect(view.getUint32(cd, true)).toBe(0x02014b50);
    expect(new TextDecoder().decode(bytes).includes("Card@2x 2.png")).toBe(true);
    expect(blob.size).toBe(2 * (30 + 11 + 5) + 2 + 2 * 46 + 11 + 13 + 22);
  });
});
