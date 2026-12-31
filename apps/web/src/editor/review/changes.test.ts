import { pickOps, type Op } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { changeCount, describeChanges, linkedPicks, orderOwnerFor, pickProp, safeCount, safeAcceptance, type LayerChange, type PropChange } from "./changes";
import { scene } from "../doc/test-utils";

const solid = (r: number, g: number, b: number) => [{ type: "solid" as const, color: { r, g, b, a: 1 }, opacity: 1, visible: true }];

describe("describeChanges", () => {
  const doc = scene({
    s: ["frame", { x: 0, y: 0, w: 393, h: 852, name: "Login", children: {
      btn: ["rectangle", { x: 24, y: 300, w: 345, h: 48, name: "Button", fills: solid(0, 0, 0) }],
      old: ["rectangle", { name: "Old banner" }],
    } }],
  });
  const created = { ...doc.get("btn")!, id: "9:1", name: "Badge", parent: "s" };
  it("discloses a wrapper's child roles without making them independently pickable", () => {
    for (const kind of ["group", "componentSet"] as const) {
      const mask = kind === "group";
      const edits: Op[] = [
        { op: "create", node: { ...created, kind } },
        { op: "move", id: "btn", parent: created.id, index: "V" },
        { op: "set", id: "btn", path: mask ? "mask" : "name", value: mask ? "alpha" : "Size=M" },
        { op: "set", id: "btn", path: mask ? "mask" : "component", value: mask ? "vector" : {} },
        { op: "set", id: "btn", path: "opacity", value: 0.5 },
      ];
      const check = {
        pending: true, recovered: true, acceptedSome: false, version: doc.version, stale: {}, blocked: {},
        orderLinks: [[1, 0], [2, 0], [3, 0]] as [number, number][],
      };
      const changes = describeChanges(doc, edits, {}, check);
      expect(changes[0]!.linked).toEqual(mask
        ? ["Button · Mask · vector"]
        : ["Button · Variant Size=M", "Button · Move property definitions to the set"]);
      expect(changes[1]!.props.map(p => p.label)).toEqual(["Opacity"]);
      const owner = orderOwnerFor(edits, check);
      expect(pickOps(edits, [{ id: "btn" }], owner)).toEqual([edits.slice(4), edits.slice(0, 4)]);
      expect(pickOps(edits, [{ id: created.id }], owner)).toEqual([edits.slice(0, 4), edits.slice(4)]);
    }
  });
  it("keeps a reparent and Ignore auto layout with the local position, separate from an ordinary rename", () => {
    const edits: Op[] = [
      { op: "move", id: "old", parent: "s", index: "V" },
      { op: "set", id: "old", path: "transform", value: { ...doc.get("old")!.transform, e: 12, f: 34 } },
      { op: "set", id: "old", path: "layout", value: { absolute: true } },
      { op: "set", id: "old", path: "name", value: "Banner" },
    ];
    const check = {
      pending: true, recovered: true, acceptedSome: false, version: doc.version, stale: {}, blocked: {},
      orderLinks: [[0, 1], [2, 1]] as [number, number][],
    };
    const changes = describeChanges(doc, edits, {}, check);
    expect(changes[0]!.props.map(p => p.label)).toEqual(["Move", "Name"]);
    expect(changes[0]!.props[0]!.linked).toEqual(["Old banner · Position 0, 0 → 12, 34", "Old banner · Move to Login", "Old banner · Ignore auto layout"]);
    const owner = orderOwnerFor(edits, check);
    const position = [{ id: "old", paths: ["transform"] }];
    expect(linkedPicks(edits, position, check, owner)).toEqual(position);
    expect(pickOps(edits, position, owner)).toEqual([edits.slice(0, 3), edits.slice(3)]);
    const stale = describeChanges(doc, edits, {}, { ...check, stale: { old: ["transform"] } });
    const rename = [{ id: "old", paths: ["name"] }];
    expect(safeAcceptance(stale, null)).toEqual(rename);
    expect(pickOps(edits, rename, owner)[0]).toEqual(edits.slice(3));
  });
  it("reviews all moves from overlapping stack corrections together without taking other properties", () => {
    const move = (id: string, f: number): Op => ({ op: "set", id, path: "transform", value: { ...doc.get(id)!.transform, f } });
    const edits: Op[] = [
      move("btn", 301), move("old", 3), move("old", 4),
      { op: "set", id: "old", path: "name", value: "Banner" },
    ];
    const check = {
      pending: true, recovered: true, acceptedSome: false, version: doc.version, stale: {}, blocked: {},
      orderLinks: [[1, 0], [2, 0]] as [number, number][],
    };
    const changes = describeChanges(doc, edits, {}, check);
    expect(changes[0]!.props[0]!.label).toBe("Stack spacing");
    expect(changes[0]!.props[0]!.linked).toEqual(["Button · Position 24, 300 → 24, 301", "Old banner · Position 0, 0 → 0, 4"]);
    const owner = orderOwnerFor(edits, check);
    expect(linkedPicks(edits, [{ id: "btn" }], check, owner)).toEqual([{ id: "btn" }, { id: "old", paths: ["transform"] }]);
    expect(linkedPicks(edits, [{ id: "old" }], check, owner)).toEqual([{ id: "old", paths: ["name"] }]);
    const stale = describeChanges(doc, edits, {}, { ...check, stale: { btn: ["transform"] } });
    expect(safeAcceptance(stale, null)).toEqual([{ id: "old" }]);

    // A later wrapper's local coordinates are owned by the wrapper,
    // even if the stored translation happens to be identical.
    edits.push({ op: "create", node: created }, move("old", 4));
    check.orderLinks.push([5, 4]);
    const wrapped = orderOwnerFor(edits, check);
    expect(linkedPicks(edits, [{ id: created.id }], check, wrapped)).toEqual([{ id: created.id }]);
    expect(linkedPicks(edits, [{ id: "btn" }], check, wrapped)).toEqual([{ id: "btn" }, { id: "old", paths: ["transform"] }]);
  });
  it("discloses the values on an explicit instance row and sends only the displayed edits", () => {
    const edits: Op[] = [
      { op: "set", id: "btn", path: "name", value: "Badge" },
      { op: "set", id: "btn", path: "opacity", value: 0.5 },
      { op: "set", id: "btn", path: "size.w", value: 44 },
      { op: "set", id: "s", path: "instance", value: {} },
      { op: "set", id: "btn", path: "cornerRadius", value: 4 },
    ];
    const check = {
      pending: true, recovered: true, acceptedSome: false, version: doc.version, stale: {}, blocked: {},
      inputIndices: [0, 1, 3, 4], orderLinks: [[0, 2], [1, 2]] as [number, number][],
    };
    const changes = describeChanges(doc, edits, {}, check);
    expect(changes.map(c => c.id)).toEqual(["s", "btn"]);
    expect(changes[0]!.props[0]!.linked).toEqual(["Button · Name Button → Badge", "Button · Opacity 100% → 50%"]);
    const owner = orderOwnerFor(edits, check);
    expect(linkedPicks(edits, [{ id: "s" }], check, owner)).toEqual([{ id: "s" }, { id: "btn", paths: ["name", "opacity"] }]);
    expect(linkedPicks(edits, [{ id: "btn" }], check, owner)).toEqual([{ id: "btn", paths: ["cornerRadius"] }]);
    const stale = describeChanges(doc, edits, {}, { ...check, stale: { s: ["instance"] } });
    expect(safeAcceptance(stale, null)).toEqual([{ id: "btn" }]);
  });
  const ops: Op[] = [
    { op: "set", id: "btn", path: "fills", value: solid(20 / 255, 115 / 255, 230 / 255) },
    { op: "set", id: "btn", path: "size.w", value: 300 },
    { op: "set", id: "btn", path: "size.h", value: 56 },
    { op: "set", id: "btn", path: "cornerRadius", value: 12 },
    { op: "delete", id: "old" },
    { op: "create", node: created },
    { op: "set", id: "9:1", path: "name", value: "New badge" },
  ];

  it("lists layers as changed / removed / added, with before → after per property", () => {
    const list = describeChanges(doc, ops, { btn: { fills: solid(0, 0, 0), "size.w": 345, "size.h": 48, cornerRadius: 0 } });
    expect(list.map((c) => [c.name, c.kind])).toEqual([
      ["Button", "changed"],
      ["Old banner", "removed"],
      ["New badge", "added"],
    ]);
    const btn = list[0]!;
    expect(btn.props.map((p) => [p.label, p.before, p.after])).toEqual([
      ["Fill", "#000000", "#1473E6"],
      ["Size", "345 × 48", "300 × 56"],
      ["Corner radius", "0", "12"],
    ]);
    expect(btn.props[1]!.paths).toEqual(["size.w", "size.h"]);
    expect(btn.props[0]!.afterColor).toBe("#1473E6");
    expect(btn.props.some((p) => p.conflict)).toBe(false);
    expect(changeCount(list)).toBe(5);
    expect(pickProp(btn, btn.props[1]!)).toEqual({ id: "btn", paths: ["size.w", "size.h"] });
  });

  it("accepts the clean #111111 demo fill and radius together across f32 wire encodings", () => {
    const short = 0.06666667;
    const widened = 0.06666667014360428;
    const live = scene({ btn: ["rectangle", { fills: solid(short, short, short), opacity: 0.8 }] });
    const edits: Op[] = [ops[0]!, ops[3]!, { op: "set", id: "btn", path: "opacity", value: 0.5 }];
    const changes = describeChanges(live, edits, { btn: {
      fills: solid(widened, widened, widened), cornerRadius: 0, opacity: 0.800000011920929,
    } });
    expect(changes[0]!.props.every((p) => !p.conflict)).toBe(true);
    expect(safeAcceptance(changes, null)).toBeNull();
  });

  it("keeps a one-step f32 color change and a sub-f32 geometry edit protected", () => {
    const live = scene({ btn: ["rectangle", { fills: solid(0.06666667, 0, 0), w: 345 }] });
    const changes = describeChanges(live, [ops[0]!, ops[1]!], { btn: {
      fills: solid(0.06666667759418488, 0, 0), "size.w": 345.000001,
    } });
    expect(changes[0]!.props.map((p) => p.conflict)).toEqual([true, true]);
    expect(safeAcceptance(changes, null)).toEqual([]);
  });

  it("flags a conflict when the live value changed after the suggestion", () => {
    // The base says the radius was 4 when the AI changed it; a later edit changed it to 0.
    const list = describeChanges(doc, ops, { btn: { cornerRadius: 4 } });
    expect(list[0]!.props.find((p) => p.label === "Corner radius")!.conflict).toBe(true);
    expect(list[0]!.props.find((p) => p.label === "Fill")!.conflict).toBe(false);
  });

  it("compares structured values independent of wire key order and maps missing paths to null", () => {
    const fills = [{ visible: true, opacity: 1, color: { a: 1, b: 0, g: 0, r: 0 }, type: "solid" }];
    const list = describeChanges(doc, [...ops, { op: "set", id: "btn", path: "styles", value: {} }], { btn: { fills, styles: null } });
    expect(safeAcceptance(list, null)).toBeNull();
  });

  it("keeps a grouped property together when one component conflicts", () => {
    const list = describeChanges(doc, ops, { btn: { "size.h": 45 } });
    expect(safeAcceptance(list, [{ id: "btn", paths: ["size"] }])).toEqual([]);
    expect(safeAcceptance(list, [{ id: "btn" }])).toEqual([{ id: "btn", paths: ["fills", "cornerRadius"] }]);
  });

  it("protects conflicts hidden under a later deletion", () => {
    const list = describeChanges(doc, [...ops, { op: "delete", id: "btn" }], { btn: { "size.w": 120 } });
    expect(safeAcceptance(list, null)).toEqual([{ id: "old" }, { id: "9:1" }]);
  });

  it("keeps a blocked creation tree and a stale property staged while accepting independent edits", () => {
    const list = describeChanges(doc, [...ops, { op: "create", node: { ...created, id: "9:2", parent: "9:1" } }], {}, {
      pending: true, recovered: true, acceptedSome: false, version: doc.version,
      stale: { btn: ["cornerRadius"] }, blocked: { old: "A child moved.", "9:2": "Variable changed." },
    });
    expect(list[1]?.blocked).toBe("A child moved.");
    expect(list[2]?.blocked).toMatch(/group/);
    expect(safeAcceptance(list, [{ id: "9:1" }])).toEqual([]);
    expect(safeAcceptance(list, null)).toEqual([{ id: "btn", paths: ["fills", "size.w", "size.h"] }]);
  });

  it("preserves the final overlapping write order without changing live or staged values", () => {
    const size = { w: 24, h: 12 };
    const staged: Op[] = [
      { op: "set", id: "btn", path: "size", value: size },
      { op: "set", id: "btn", path: "size.h", value: 64 },
      { op: "set", id: "btn", path: "size", value: { w: 40, h: 80 } },
    ];
    expect(describeChanges(doc, staged, {})[0]?.props[0]?.after).toBe("40 × 80");
    expect(describeChanges(doc, staged.slice(0, 2), {})[0]?.props[0]?.after).toBe("24 × 64");
    expect(size.h).toBe(12);
    expect(doc.get("btn")?.size).toEqual({ w: 345, h: 48 });
  });

  it("hides derived-only rows while retaining names of newly materialized targets after earlier decisions", () => {
    const staged: Op[] = [
      { op: "create", node: created },
      { op: "create", node: { ...created, id: "9:2", parent: "9:1", name: "Status" } },
      { op: "set", id: "old", path: "size.h", value: 42 }, // derived from layout
      { op: "set", id: "9:2", path: "opacity", value: 0.5 },
      { op: "set", id: "btn", path: "name", value: "Continue" },
    ];
    const report = {
      pending: true, recovered: false, acceptedSome: false, version: doc.version, stale: {}, blocked: {}, inputIndices: [0, 3, 4],
    };
    expect(describeChanges(doc, staged, {}, report).map((c) => c.name)).toEqual(["Badge", "Status", "Continue"]);
    expect(describeChanges(doc, staged.slice(2), {}, report, staged).map((c) => c.id)).toEqual(["9:2", "btn"]);
  });

  it("skips layers the run added and removed again", () => {
    const list = describeChanges(doc, [{ op: "create", node: created }, { op: "delete", id: "9:1" }], undefined);
    expect(list).toEqual([]);
  });

  it("shows the last creation when a layer ID is restored", () => {
    const first: Op[] = [
      { op: "create", node: created },
      { op: "set", id: created.id, path: "name", value: "Interim name" },
      { op: "delete", id: created.id },
      { op: "create", node: { ...created, name: "Restored" } },
    ];
    const next: Op[] = [
      { op: "delete", id: "btn" },
      { op: "create", node: { ...doc.get("btn")!, name: "Updated button" } },
    ];
    expect(describeChanges(doc, [...first, ...next], {}).map(c => [c.name, c.kind])).toEqual([
      ["Restored", "added"], ["Updated button", "replaced"],
    ]);
    expect(describeChanges(doc, [...next, { op: "delete", id: "btn" }], {})[0]?.kind).toBe("removed");
  });

  it("keeps an unrelated ID collision distinct from replacing a live layer", () => {
    const list = describeChanges(doc, [{ op: "create", node: { ...created, id: "btn" } }], {}, {
      pending: true, recovered: false, acceptedSome: false, version: doc.version, stale: {}, blocked: { btn: "In use" },
    });
    expect(list[0]).toMatchObject({ kind: "added", blocked: "In use" });
    expect(safeAcceptance(list, null)).toEqual([]);
  });

  it("names the variables a change binds or unbinds", () => {
    const d = scene({
      v: ["frame", { name: "color/primary" }],
      b: ["rectangle", { name: "Button", boundVariables: { "fills.0.color": "v" } }],
    });
    const list = describeChanges(d, [{ op: "set", id: "b", path: "boundVariables", value: null }], {});
    expect(list[0]!.props.map((p) => [p.label, p.before, p.after])).toEqual([["Variables", "color/primary", "None"]]);
  });
});

describe("safeCount", () => {
  const prop = (label: string, conflict = false): PropChange => ({ paths: [label], label, before: "1", after: "2", conflict });
  const layer = (name: string, props: PropChange[], extra: Partial<LayerChange> = {}): LayerChange => ({ id: name as LayerChange["id"], name, kind: "changed", moved: false, props, ...extra });

  it("counts what acceptance can take, leaving conflicts and blocked layers staged", () => {
    const list = [layer("A", [prop("Fill", true), prop("Radius")]), layer("B", [prop("Gap")]), layer("C", [], { kind: "removed", blockedDeletion: true })];
    expect(changeCount(list)).toBe(4);
    expect(safeCount(list)).toBe(2);
    expect(safeCount([layer("D", [], { kind: "added" })])).toBe(1);
  });
});
