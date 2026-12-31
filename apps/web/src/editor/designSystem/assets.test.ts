import { describe, expect, it } from "vitest";
import { scene } from "../doc/test-utils";
import { assetDrop, assetFolders, insertedMain, libraryFolders } from "./assets";

const doc = () =>
  scene({
    "1:1": ["frame", { name: "Buttons", x: 0, y: 0, w: 400, h: 300, children: {
      "1:2": ["componentSet", { name: "Button", x: 20, y: 20, w: 300, h: 200, component: { description: "Primary action" }, children: {
        "1:3": ["component", { name: "Size=Lg", x: 0, y: 100, w: 120, h: 48 }],
        "1:4": ["component", { name: "Size=Sm", x: 0, y: 0, w: 80, h: 32 }],
      } }],
    } }],
    "2:1": ["component", { name: "Avatar", x: 600, y: 0, w: 40, h: 40 }],
    "3:1": ["frame", { name: "Screen", x: 0, y: 500, w: 390, h: 800, autoLayout: { mode: "vertical", gap: 8, padding: { top: 0, right: 0, bottom: 0, left: 0 }, mainAlign: "start", crossAlign: "start", crossGap: 0, reverseZ: false, strokesInLayout: false, wrap: false, wrapAlign: "start" }, children: {
      "3:2": ["rectangle", { x: 0, y: 0, w: 390, h: 100 }],
      "3:3": ["rectangle", { x: 0, y: 108, w: 390, h: 100 }],
    } }],
    "4:1": ["instance", { name: "Avatar", x: 600, y: 100, w: 40, h: 40, instance: { componentId: "2:1" } }],
  });

describe("assets", () => {
  it("lists a set as one asset, in page ▸ frame folders, and searches names, variants and folders", () => {
    const folders = assetFolders(doc());
    expect(folders.map((f) => [f.path, f.assets.map((a) => [a.name, a.variants])])).toEqual([
      ["0:1 / Buttons", [["Button", 2]]],
      ["0:1", [["Avatar", 0]]],
    ]);
    expect(folders[0]!.assets[0]!.description).toBe("Primary action");
    expect(assetFolders(doc(), "sm").map((f) => f.assets.map((a) => a.name))).toEqual([["Button"]]);
    expect(assetFolders(doc(), "buttons").flatMap((f) => f.assets.map((a) => a.name))).toEqual(["Button"]);
    expect(assetFolders(doc(), "nothing")).toEqual([]);
  });

  it("is remembered per document revision and leaves out mains inside mains or instances", () => {
    const d = scene({
      "1:1": ["component", { name: "Card", children: { "1:2": ["component", { name: "Inner" }] } }],
      "2:1": ["instance", { name: "Copy", instance: { componentId: "1:1" }, children: { "2:2": ["component", { name: "InInstance" }] } }],
    });
    const first = assetFolders(d);
    expect(first.flatMap((f) => f.assets.map((a) => a.name))).toEqual(["Card"]);
    expect(assetFolders(d)).toBe(first);
    d.applyLenient([{ op: "set", id: "1:1", path: "name", value: "Card 2" }]);
    expect(assetFolders(d)).not.toBe(first);
    expect(assetFolders(d)[0]!.assets[0]!.name).toBe("Card 2");
  });

  it("marks assets hidden when publishing: the flag, or a name starting with . or _", () => {
    const d = scene({
      "1:1": ["component", { name: "Card", x: 0, y: 0, w: 10, h: 10, component: { hiddenFromPublishing: true } }],
      "2:1": ["component", { name: ".Private", x: 20, y: 0, w: 10, h: 10 }],
      "3:1": ["component", { name: "Shown", x: 40, y: 0, w: 10, h: 10 }],
    });
    expect(assetFolders(d).flatMap((f) => f.assets.map((a) => [a.name, !!a.hidden]))).toEqual([
      ["Card", true],
      [".Private", true],
      ["Shown", false],
    ]);
  });

  it("groups a library's items as in its file: page ▸ frame, pages A–Z, unplaced first", () => {
    const item = (name: string, page?: string, frame?: string) => ({ name, page, frame });
    const items = [item("Z"), item("B", "Icons"), item("A", "Buttons", "Primary"), item("C", "Buttons", "Primary"), item("D", "buttons 2")];
    expect(libraryFolders(items).map((f) => [f.path, f.items.map((i) => i.name)])).toEqual([
      ["", ["Z"]],
      ["Buttons / Primary", ["A", "C"]],
      ["buttons 2", ["D"]],
      ["Icons", ["B"]],
    ]);
  });

  it("inserts a set's top-left variant", () => {
    expect(insertedMain(doc(), "1:2")?.id).toBe("1:4");
    expect(insertedMain(doc(), "2:1")?.id).toBe("2:1");
  });

  it("drops into the frame under the pointer, into an auto-layout flow at its place, or swaps with ⌥", () => {
    const d = doc();
    const drop = (...a: Parameters<typeof assetDrop>) => assetDrop(...a)?.command;
    expect(drop(d, "0:1", "2:1", { w: 40, h: 40 }, { x: 1000, y: 1000 }, false)).toEqual({ command: "instance.create", args: { component: "2:1", parent: "0:1", x: 980, y: 980 } });
    expect(drop(d, "0:1", "2:1", { w: 40, h: 40 }, { x: 100, y: 250 }, false)).toEqual({ command: "instance.create", args: { component: "2:1", parent: "1:1", x: 80, y: 230 } });
    expect(assetDrop(d, "0:1", "2:1", { w: 40, h: 40 }, { x: 100, y: 640 }, false)?.line).not.toBeNull();
    expect(drop(d, "0:1", "2:1", { w: 40, h: 40 }, { x: 100, y: 640 }, false)).toEqual({ command: "instance.create", args: { component: "2:1", parent: "3:1", position: 1 } });
    expect(drop(d, "0:1", "1:2", { w: 80, h: 32 }, { x: 620, y: 120 }, true)).toEqual({ command: "instance.swap", args: { id: "4:1", component: "1:2", carry: "textOnly" } });
  });

  it("hits what the canvas draws and places into what the document has there", () => {
    const d = doc();
    // Drawn: the instance at 600,100 moved onto the frame's spot; the document still has it where it was.
    const instance = d.get("4:1")!;
    const drawn = { get: (id: string) => (id === "4:1" ? { ...instance, transform: { ...instance.transform, e: 100, f: 250 } } : d.get(id)), children: (id: string) => d.children(id) };
    const placed = { get: (id: string) => (id === "4:1" ? undefined : d.get(id)), children: (id: string) => d.children(id).filter((c) => c !== "4:1") };
    const drop = (p: { x: number; y: number }, swap: boolean) => assetDrop(placed, "0:1", "1:2", { w: 40, h: 40 }, p, swap, drawn)?.command;
    // ⌥ over the instance as drawn swaps it (the canvas then decides whether it may).
    expect(drop({ x: 110, y: 260 }, true)).toEqual({ command: "instance.swap", args: { id: "4:1", component: "1:2", carry: "textOnly" } });
    // Where the document has it, nothing is drawn: no swap, a new instance on the page.
    expect(drop({ x: 620, y: 120 }, true)).toMatchObject({ command: "instance.create", args: { parent: "0:1" } });
  });
});
