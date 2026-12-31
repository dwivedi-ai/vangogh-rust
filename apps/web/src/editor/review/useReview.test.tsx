import type { Op, RunState } from "@vangogh/engine";
import { renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { ActivitySnapshot, DocSnapshot } from "../doc/session";
import { scene } from "../doc/test-utils";
import { useReview } from "./useReview";

const canvas = { doc: scene({ "1:1": ["rectangle", {}] }), version: 1 } as DocSnapshot;
const run = (ops: Op[]) => ({ info: { runId: "R", status: "running" }, ops, events: [] }) as unknown as RunState;
let runs = new Map([["R", run([{ op: "set", id: "1:1", path: "opacity", value: 0.5 }])]]);
vi.mock("../doc/useFileSync", async (orig) => ({
  ...(await orig<object>()),
  useDoc: (select: (s: DocSnapshot) => unknown) => select(canvas),
  useActivity: (select: (s: ActivitySnapshot) => unknown) => select({ runs, pending: 0 } as unknown as ActivitySnapshot),
}));

it("is the same object until the suggestion changes, so what draws it isn't drawn again", () => {
  const { result, rerender } = renderHook(() => useReview());
  const first = result.current;
  expect(first?.preview?.count).toBe(1);
  rerender();
  expect(result.current).toBe(first);
  runs = new Map([["R", run([...runs.get("R")!.ops, { op: "delete", id: "1:1" }])]]);
  rerender();
  expect(result.current).not.toBe(first);
  expect(result.current?.ops).toHaveLength(2);
});
