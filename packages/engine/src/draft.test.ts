import { expect, it } from "vitest";
import type { Node, Op } from "./generated";
import { pickOps } from "./draft";

const create = (id: string, parent: string): Op => ({ op: "create", node: { id, parent } as Node });

it("does not include unrelated children or deletions in a property decision", () => {
  const ops: Op[] = [
    { op: "set", id: "A", path: "name", value: "Review" },
    create("B", "A"),
    { op: "delete", id: "A" },
  ];
  expect(pickOps(ops, [{ id: "A", paths: ["name"] }])).toEqual([ops.slice(0, 1), ops.slice(1)]);
});

it("ignores an already decided property without taking a remaining move", () => {
  const ops: Op[] = [{ op: "move", id: "A", parent: "B", index: "Z" }];
  expect(pickOps(ops, [{ id: "A", paths: ["opacity"] }])).toEqual([[], ops]);
});

it("terminates on cycles in a damaged proposal", () => {
  const cyclic = [create("A", "B"), create("B", "A")];
  expect(pickOps(cyclic, [{ id: "A" }])).toEqual([cyclic, []]);
  expect(pickOps(cyclic, [{ id: "C" }])).toEqual([[], cyclic]);
});
