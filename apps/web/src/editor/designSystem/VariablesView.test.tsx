import type { Node } from "@vangogh/engine";
import { TooltipProvider } from "@vangogh/ui";
import { act, fireEvent, render } from "@testing-library/react";
import { useRef, useSyncExternalStore } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { VariablesView } from "./VariablesView";
import { useVariablesView } from "./viewState";

const MODE = "m1";
const collection = { id: "C", kind: "variableCollection", parent: "D", name: "Tokens", variableCollection: { modes: [{ modeId: MODE, name: "Mode 1" }], defaultModeId: MODE } } as unknown as Node;
const variable = { id: "v1", kind: "variable", parent: "C", name: "space/sm", variable: { resolvedType: "float", valuesByMode: { [MODE]: 4 }, description: "", scopes: [] } } as unknown as Node;

// A document store whose document object can change while the variables stay the same (what a
// canvas edit in an AI decision's commit window does: a new decided document, same variables).
const makeDoc = () => ({ get: (id: string) => ({ C: collection, v1: variable })[id], children: (id: string) => (id === "C" ? ["v1"] : []) });
let snap = { doc: makeDoc() };
const listeners = new Set<() => void>();
const swapDoc = () => act(() => ((snap = { doc: makeDoc() }), listeners.forEach((l) => l())));
vi.mock("../doc/useFileSync", () => ({
  useDoc: <T,>(sel: (s: typeof snap) => T, eq: (a: T, b: T) => boolean = Object.is): T => {
    const cache = useRef<{ value: T } | null>(null);
    const get = () => {
      const next = sel(snap);
      if (cache.current && eq(cache.current.value, next)) return cache.current.value;
      cache.current = { value: next };
      return next;
    };
    return useSyncExternalStore((l) => (listeners.add(l), () => listeners.delete(l)), get, get);
  },
  docSnapshot: () => snap,
  activeSession: () => null,
}));
vi.mock("./variables", async (orig) => ({ ...(await orig<object>()), collections: () => [collection], variablesOf: () => [variable] }));
const tableRenders = vi.fn();
vi.mock("./VariableTable", () => ({ VariableTable: () => (tableRenders(), <div data-testid="table" />) }));

const ui = () =>
  render(
    <TooltipProvider>
      <VariablesView />
    </TooltipProvider>,
  );

afterEach(() => {
  useVariablesView.setState({ open: false, minimized: false });
  tableRenders.mockClear();
});

describe("Local variables view", () => {
  it("doesn't re-render the table when only the document object changes, unless searching (L6)", () => {
    useVariablesView.setState({ open: true });
    const { getByRole } = ui();
    const before = tableRenders.mock.calls.length;
    swapDoc();
    expect(tableRenders.mock.calls.length).toBe(before);
    fireEvent.change(getByRole("textbox", { name: "Search variables" }), { target: { value: "sm" } });
    const searching = tableRenders.mock.calls.length;
    swapDoc();
    expect(tableRenders.mock.calls.length).toBeGreaterThan(searching); // a search reads the document
  });

  it("full-window, Tab stays inside the view; minimized, it doesn't (L9)", () => {
    useVariablesView.setState({ open: true });
    const { getByRole } = ui();
    const view = getByRole("dialog", { name: "Local variables" });
    const controls = [...view.querySelectorAll<HTMLElement>("button:not([disabled]), input:not([disabled])")].filter((el) => !el.closest("[hidden]"));
    const last = controls[controls.length - 1]!;
    last.focus();
    fireEvent.keyDown(last, { key: "Tab" });
    expect(document.activeElement).toBe(controls[0]);
    fireEvent.keyDown(controls[0]!, { key: "Tab", shiftKey: true });
    expect(document.activeElement).toBe(last);
    act(() => useVariablesView.setState({ minimized: true }));
    last.focus();
    const tab = fireEvent.keyDown(last, { key: "Tab" });
    expect(tab).toBe(true); // not prevented: the floating window lets focus go on to the editor
  });
});
