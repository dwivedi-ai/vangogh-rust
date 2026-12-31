import type { Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { CLIPBOARD_FORMAT, buildPayload, parsePayload, pasteFrom, pasteHerePlacement, pasteOverPlacement, pastePlacement, pasteTargets, replaceSettingsCommands } from "./transfer";
import { PAGE, scene } from "../doc/test-utils";

const doc = () =>
  scene({
    a: ["frame", { x: 0, y: 0, w: 400, h: 800, children: { card: ["frame", { x: 20, y: 40, w: 200, h: 100, children: { dot: ["rectangle", { x: 5, y: 5, w: 8, h: 8 }] } }] } }],
    b: ["frame", { x: 600, y: 0, w: 400, h: 800 }],
  });

describe("clipboard payload", () => {
  it("keeps the file for an image with no definitions", () => {
    const image = { type: "image", hash: "a".repeat(64), width: 2, height: 1, scaleMode: "fill", scale: 1, opacity: 1, visible: true } as const;
    const d = scene({ photo: ["rectangle", { w: 2, h: 1, fills: [image] }] });
    const payload = parsePayload(JSON.stringify(buildPayload(d, ["photo"], { id: "Kit", doc: d })))!;
    expect(pasteFrom(payload)).toEqual({ from: { file: "Kit", definitions: [] } });
    expect(payload.nodes[0]?.fills).toEqual([image]);
  });

  it("copies subtrees with page-space top-level transforms and round-trips as text", () => {
    const d = doc();
    const p = buildPayload(d, ["card"])!;
    expect(p.nodes.map((n) => n.id)).toEqual(["card", "dot"]);
    expect(p.nodes[0]!.transform.e).toBe(20);
    expect(p.parents).toEqual({ card: "a" });
    expect(p.bounds).toEqual({ x: 20, y: 40, w: 200, h: 100 });
    expect(parsePayload(JSON.stringify(p))).toEqual(p);
    expect(parsePayload("hello")).toBeNull();
    expect(parsePayload(`{"format":"${CLIPBOARD_FORMAT}","nodes":[]}`)).toBeNull();
  });
});

describe("pastePlacement (Figma, UF2.1)", () => {
  const near = { x: -100, y: -100, w: 1600, h: 1000 };
  const far = { x: 5000, y: 5000, w: 1000, h: 800 };

  it("pastes into a selected frame at the same place as in the original parent, else centred", () => {
    const d = doc();
    const p = buildPayload(d, ["card"])!;
    expect(pastePlacement(d, p, PAGE, ["b"], near)).toEqual({ parent: "b", dx: 600, dy: 0, reveal: true });
    expect(pastePlacement(d, p, PAGE, ["a"], near)).toEqual({ parent: "a", dx: 0, dy: 0, reveal: true });
    const small = scene({ a: ["frame", { w: 400, h: 400, children: { card: ["frame", { x: 20, y: 40, w: 200, h: 100 }] } }], s: ["frame", { x: 600, y: 0, w: 100, h: 100 }] });
    const q = buildPayload(small, ["card"])!;
    expect(pastePlacement(small, q, PAGE, ["s"], near)).toEqual({ parent: "s", dx: 530, dy: -40, reveal: true }); // too big: centred
  });

  it("otherwise pastes back into the original parent, in place", () => {
    const d = doc();
    const p = buildPayload(d, ["card"])!;
    expect(pastePlacement(d, p, PAGE, [], near)).toEqual({ parent: "a", dx: 0, dy: 0 });
    expect(pastePlacement(d, p, PAGE, ["card"], near)).toEqual({ parent: "a", dx: 0, dy: 0 }); // can't paste into itself
    expect(pastePlacement(d, p, "other-page", [], null)).toEqual({ parent: "other-page", dx: 0, dy: 0 });
  });

  it("far from the view (outside it grown by half), the paste lands in the middle of the view", () => {
    const d = doc();
    const p = buildPayload(d, ["card"])!;
    // Centre of the view: (5500, 5400); the card is 200 × 100 at (20, 40).
    expect(pastePlacement(d, p, PAGE, [], far)).toEqual({ parent: PAGE, dx: 5380, dy: 5310 });
    expect(pastePlacement(d, p, PAGE, ["b"], far)).toEqual({ parent: PAGE, dx: 5380, dy: 5310 });
    // Just outside the view, but inside the grown area: still in place.
    expect(pastePlacement(d, p, PAGE, [], { x: 300, y: 200, w: 400, h: 400 })).toEqual({ parent: "a", dx: 0, dy: 0 });
    // In the middle of the view there's a frame it fits in: it goes inside.
    const v = { x: 600, y: 0, w: 400, h: 800 };
    expect(pastePlacement(d, p, PAGE, [], { ...v, x: 5600 }).parent).toBe(PAGE);
    const withFrame = scene({ a: ["frame", { w: 400, h: 400, children: { card: ["frame", { x: 20, y: 40, w: 200, h: 100 }] } }], z: ["frame", { x: 5000, y: 5000, w: 1000, h: 800 }] });
    expect(pastePlacement(withFrame, buildPayload(withFrame, ["card"])!, PAGE, [], far).parent).toBe("z");
  });
});

describe("pasteOverPlacement (⇧⌘V, UF2.2)", () => {
  it("puts the copy right above the selected layer, in its parent, at its top-left", () => {
    const d = doc();
    const p = buildPayload(d, ["card"])!;
    expect(pasteOverPlacement(d, p, "b")).toEqual({ parent: PAGE, dx: 580, dy: -40, position: 2 });
    expect(pasteOverPlacement(d, p, "a")).toEqual({ parent: PAGE, dx: -20, dy: -40, position: 1 });
  });
});

describe("paste to replace keeps the place in the layout (⇧⌘R, UF2.2b)", () => {
  const node = (over: Partial<Node>): Node => ({ ...({ id: "1:1", kind: "rectangle" } as Node), ...over });
  it("carries constraints and the layout item over; hug only where the copy can hug", () => {
    const old = node({ constraints: { horizontal: "stretch", vertical: "max" }, layout: { sizingH: "fill", sizingV: "hug", absolute: false, minW: 40 } as Node["layout"] });
    expect(replaceSettingsCommands(old, node({ kind: "rectangle" }), ["2:1"])).toEqual([
      { command: "node.setConstraints", args: { ids: ["2:1"], horizontal: "stretch", vertical: "max" } },
      { command: "node.setLayout", args: { ids: ["2:1"], sizingH: "fill", sizingV: "fixed", absolute: false, minW: 40 } },
    ]);
    expect(replaceSettingsCommands(old, node({ kind: "text" }), ["2:1"])[1]!.args.sizingV).toBe("hug");
    expect(replaceSettingsCommands(node({}), node({}), ["2:1"])).toEqual([]);
  });
});

describe("paste into several frames (UF2.19)", () => {
  it("targets every selected frame when two or more frames (and nothing else) are selected", () => {
    const d = doc();
    const payload = buildPayload(d, ["dot"])!;
    expect(pasteTargets(d, payload, ["a", "b"])).toEqual(["a", "b"]);
    expect(pasteTargets(d, payload, ["a"])).toEqual([]);
    expect(pasteTargets(d, payload, ["a", "dot"])).toEqual([]);
  });
});

describe("pasteHerePlacement (Paste here, Figma; UF2.28)", () => {
  const flow = { mode: "horizontal" as const, gap: 8, padding: { top: 8, right: 8, bottom: 8, left: 8 } };
  const d = () =>
    scene({
      a: ["frame", { x: 0, y: 0, w: 400, h: 800, children: { card: ["frame", { x: 20, y: 40, w: 200, h: 100 }], row: ["frame", { x: 20, y: 300, w: 300, h: 200, autoLayout: flow as never, children: { inner: ["frame", { x: 8, y: 8, w: 150, h: 150, autoLayout: flow as never }] } }], top: ["rectangle", { x: 0, y: 700, w: 10, h: 10 }] } }],
      b: ["frame", { x: 600, y: 0, w: 400, h: 800 }],
    });

  it("puts the copy's top-left at the cursor, in the frame under it", () => {
    const doc = d();
    const p = buildPayload(doc, ["card"])!; // 200 × 100 at (20, 40)
    expect(pasteHerePlacement(doc, p, PAGE, { x: 700, y: 50 })).toEqual({ parent: "b", dx: 680, dy: 10 });
    expect(pasteHerePlacement(doc, p, PAGE, { x: -300, y: -300 })).toEqual({ parent: PAGE, dx: -320, dy: -340 });
  });

  it("over an auto-layout frame, pastes on top of it rather than into its flow", () => {
    const doc = d();
    const p = buildPayload(doc, ["card"])!;
    // Over "row" (and "inner" inside it, both auto layout): into "a", right above "row".
    const kids = doc.children("a");
    expect(pasteHerePlacement(doc, p, PAGE, { x: 40, y: 320 })).toEqual({ parent: "a", dx: 20, dy: 280, position: kids.indexOf("row") + 1 });
    expect(pasteHerePlacement(doc, p, PAGE, { x: 300, y: 480 })).toEqual({ parent: "a", dx: 280, dy: 440, position: kids.indexOf("row") + 1 });
  });

  it("keeps screens on the page", () => {
    const doc = scene({ s: ["frame", { x: 0, y: 0, w: 393, h: 852, screen: { device: "phone", presetId: "iphone-16" } as never }], b: ["frame", { x: 600, y: 0, w: 400, h: 800 }] });
    expect(pasteHerePlacement(doc, buildPayload(doc, ["s"])!, PAGE, { x: 700, y: 10 })).toEqual({ parent: PAGE, dx: 700, dy: 10 });
  });
});
