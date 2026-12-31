import { renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { structuralChange, useListGeneration } from "./listGeneration";

const red = { type: "solid", color: { r: 1, g: 0, b: 0, a: 1 } };
const blue = { type: "solid", color: { r: 0, g: 0, b: 1, a: 1 } };
const green = { type: "solid", color: { r: 0, g: 1, b: 0, a: 1 } };

describe("list generation (H1 U19: an open picker never edits a different paint)", () => {
  it("counts removals, additions and reorders as structural; one in-place edit is not", () => {
    expect(structuralChange([red, blue], [red])).toBe(true);
    expect(structuralChange([red], [red, blue])).toBe(true);
    expect(structuralChange([red, blue], [blue, red])).toBe(true);
    expect(structuralChange([red, blue], [red, green])).toBe(false); // editing one paint (the picker's own edit)
    expect(structuralChange([red, blue], [{ ...red }, blue])).toBe(false); // a fresh copy of the same list
  });

  it("bumps the generation (remounting rows, closing pickers) only on structural changes", () => {
    const { result, rerender } = renderHook(({ list }) => useListGeneration(list), { initialProps: { list: [red, blue] as unknown[] } });
    const g0 = result.current;
    rerender({ list: [green, blue] });
    expect(result.current).toBe(g0);
    rerender({ list: [blue, green] });
    expect(result.current).toBe(g0 + 1);
    rerender({ list: [blue] });
    expect(result.current).toBe(g0 + 2);
  });
});
