import { describe, expect, it } from "vitest";
import { moveToSlot } from "./dragReorder";
import { reorderSteps } from "./variableCommands";

/** Applies `variable.reorder` steps the way the command does (position among the others). */
function apply(order: string[], steps: { id: string; position: number }[]): string[] {
  const out = [...order];
  for (const s of steps) {
    out.splice(out.indexOf(s.id), 1);
    out.splice(s.position, 0, s.id);
  }
  return out;
}

describe("variable reorder steps", () => {
  it("turn the current order into the final one with one step per moved variable", () => {
    const cur = ["a", "b", "c", "d", "e"];
    for (const [picked, slot] of [
      [[0], 5],
      [[4], 0],
      [[1, 3], 0],
      [[0, 4], 2],
      [[2], 2],
      [[0, 1], 4],
      [[3, 4], 0],
    ] as const) {
      const final = moveToSlot(cur, [...picked], slot);
      const steps = reorderSteps(cur, final, picked.map((i) => cur[i]!));
      expect(apply(cur, steps)).toEqual(final);
      expect(steps.length).toBeLessThanOrEqual(picked.length);
      // No step leaves its variable where it was (the command refuses those).
      let o = [...cur];
      for (const st of steps) {
        expect(o.indexOf(st.id)).not.toBe(st.position);
        o = apply(o, [st]);
      }
    }
  });
});
