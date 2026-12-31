import type { Node } from "@vangogh/engine";
import { TooltipProvider } from "@vangogh/ui";
import { fireEvent, render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { VariableTable } from "./VariableTable";

const MODE = "m1";
const variable = (id: string, name: string): Node =>
  ({ id, kind: "variable", parent: "C", name, variable: { resolvedType: "FLOAT", valuesByMode: { [MODE]: 1 }, description: "", scopes: [] } }) as unknown as Node;
const collection = { id: "C", kind: "variableCollection", name: "Tokens", variableCollection: { modes: [{ modeId: MODE, name: "Mode 1" }], defaultModeId: MODE } } as unknown as Node;
// Document order: color/bg, space/sm, then color/Color 2 (created inside the color group later).
const vars = [variable("v1", "color/bg"), variable("v2", "space/sm"), variable("v3", "color/Color 2")];
const doc = { get: (id: string) => vars.find((v) => v.id === id) ?? (id === "C" ? collection : undefined) };
vi.mock("../doc/useFileSync", () => ({
  useDoc: <T,>(sel: (s: { doc: unknown }) => T) => sel({ doc }),
  docSnapshot: () => ({ doc }),
}));

const ui = () =>
  render(
    <TooltipProvider>
      <VariableTable collection={collection} variables={vars} filtered={false} group="" />
    </TooltipProvider>,
  );
const selectedNames = (c: HTMLElement) => [...c.querySelectorAll('[role="row"][aria-selected="true"]')].map((r) => r.getAttribute("data-var-row"));

describe("variables table selection (L2)", () => {
  it("⇧-click selects the range as shown, grouped", () => {
    const { container } = ui();
    const name = (id: string) => container.querySelector(`[data-var-row="${id}"] [role="rowheader"]`)!;
    fireEvent.click(name("v1"));
    fireEvent.click(name("v3"), { shiftKey: true });
    expect(selectedNames(container)).toEqual(["v1", "v3"]); // color/bg, color/Color 2 — not space/sm
  });

  it("↓ moves to the next row shown", () => {
    Element.prototype.scrollIntoView = vi.fn(); // (jsdom has none)
    const { container } = ui();
    fireEvent.click(container.querySelector('[data-var-row="v1"] [role="rowheader"]')!);
    fireEvent.keyDown(container.querySelector('[role="grid"]')!, { key: "ArrowDown" });
    expect(selectedNames(container)).toEqual(["v3"]);
  });
});
