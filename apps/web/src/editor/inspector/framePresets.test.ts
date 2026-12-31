import type { Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { FRAME_PRESETS, enclosedLayers, neighbourFrameCommand, presetFrameCommand, sizePresetOf } from "./framePresets";

const node = (id: string, x: number, y: number, w: number, h: number, extra: Partial<Node> = {}): Node =>
  ({
    id, kind: "rectangle", name: id, parent: "p", index: "a", visible: true, locked: false,
    transform: { a: 1, b: 0, c: 0, d: 1, e: x, f: y }, size: { w, h }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false,
    ...extra,
  }) as Node;

function scene(kids: Node[]) {
  const all = [{ ...node("p", 0, 0, 0, 0), kind: "page", parent: null } as Node, ...kids];
  return { get: (id: string) => all.find((n) => n.id === id), children: (id: string) => all.filter((n) => n.parent === id).map((n) => n.id) };
}

describe("frame presets (UF2.11)", () => {
  it("device categories come from the device presets and make screens; the rest are plain", () => {
    const phone = FRAME_PRESETS.find((c) => c.id === "phone")!;
    expect(phone.presets.length).toBeGreaterThan(0);
    expect(phone.presets.every((p) => p.presetId)).toBe(true);
    expect(FRAME_PRESETS.find((c) => c.id === "paper")!.presets.some((p) => p.presetId)).toBe(false);
  });

  it("a preset requests placement beside the current page contents", () => {
    expect(presetFrameCommand("p", { name: "iPhone 16", presetId: "iphone-16", w: 393, h: 852 })).toEqual({
      command: "frame.create", args: { beside: "p", presetId: "iphone-16" },
    });
    expect(presetFrameCommand("p", { name: "A4", w: 595, h: 842 })).toEqual({
      command: "frame.create", args: { beside: "p", screen: false, presetName: "A4", w: 595, h: 842, fill: "#FFFFFF" },
    });
  });

  it("the + requests adjacent placement with the source size and naming (UF2.11c)", () => {
    const frame = node("a", 0, 0, 100, 200, { kind: "frame", name: "A4 - 1" });
    expect(neighbourFrameCommand(frame)).toEqual({
      command: "frame.create", args: { beside: "a", w: 100, h: 200, screen: false, presetName: "A4", fill: "#FFFFFF" },
    });
    const screen = node("phone", 40, 30, 393, 852, { kind: "frame", screen: { device: "phone", presetId: "iphone-16" } });
    expect(neighbourFrameCommand(screen).args).toEqual({ beside: "phone", w: 393, h: 852, device: "phone", presetId: "iphone-16" });
  });

  it("a frame drawn around layers wraps the visible, unlocked ones entirely inside it", () => {
    const doc = scene([node("in", 10, 10, 20, 20), node("edge", 90, 10, 20, 20), node("locked", 10, 50, 10, 10, { locked: true }), node("hidden", 50, 50, 10, 10, { visible: false })]);
    expect(enclosedLayers(doc, "p", { x: 0, y: 0, w: 100, h: 100 })).toEqual(["in"]);
  });
});

describe("preset frame names (UF2.27)", () => {
  it("reads the size preset back from a “<preset> - N” name", () => {
    expect(sizePresetOf("A4 - 1")).toBe("A4");
    expect(sizePresetOf("Slide 16:9 - 12")).toBe("Slide 16:9");
    // Not a preset, not numbered that way, or a device preset (screens keep theirs in presetId).
    for (const name of ["Frame 1", "A4", "A4 - x", "Poster - 2", "iPhone 16 - 1", "A4 -1"]) expect(sizePresetOf(name)).toBeUndefined();
  });
});
