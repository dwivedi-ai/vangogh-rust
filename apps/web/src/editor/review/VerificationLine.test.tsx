import type { Verification } from "@vangogh/engine";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { VerificationLine } from "./VerificationLine";
import { useEditor } from "../store";

const run = vi.fn(async (..._args: unknown[]) => ({ select: [] }));
vi.mock("../doc/actions", async (orig) => ({ ...(await orig<object>()), run: (...a: unknown[]) => run(...a) }));

const fix = { label: "Bind to color/bg/surface", command: "variable.bind", args: { ids: ["1:2"], path: "fills.0.color", variable: "5:1" }, available: true };
const record: Verification = {
  lint: { new: [], issues: 0, hints: 0, notes: 0, fixed: 0, layers: 2 },
  system: {
    screens: ["1:1"],
    contrast: 0,
    unbound: [
      { nodeId: "1:2", property: "fills.0.color", color: "#ff0000", fix },
      { nodeId: "1:3", property: "strokes.0.color", color: "#00ff00" },
    ],
    unboundCount: 2,
    detached: [],
    componentShare: { before: 0.5, after: 0.5 },
    boundColors: { before: 1, after: 0.6 },
  },
};

afterEach(() => vi.clearAllMocks());

describe("VerificationLine (D32)", () => {
  it("reveals historical library evidence without requiring new lint findings", () => {
    const evidence = [{ text: "Northline · revision 3 · Source unavailable", library: ["kit", 3] as [string, number] },
      { text: "Retained override · <b>Pay $84.00</b>" }];
    const system = { ...record.system!, unbound: [], unboundCount: 0, boundColors: { before: 1, after: 1 }, evidence };
    render(<VerificationLine verification={{ ...record, system }} runId="R3" />);
    expect(screen.queryByText(evidence[0]!.text)).toBeNull();
    fireEvent.click(screen.getByRole("button", { expanded: false }));
    for (const row of evidence) expect(screen.getByText(row.text)).toBeTruthy();
  });

  it("is one calm line that expands to the colours and the share that moved", () => {
    render(<VerificationLine verification={record} runId="R1" />);
    const line = screen.getByRole("button", { expanded: false });
    expect(line.textContent).toBe("No new lint findings · 2 unbound colors · bound colors 100% → 60%");
    fireEvent.click(line);
    expect(screen.getByText("#FF0000")).toBeTruthy();
    expect(screen.getByText("Colors bound to variables")).toBeTruthy();
    // Before it's accepted the layers aren't what a fix would change: no Fix, a quiet note.
    expect(screen.queryByRole("button", { name: "Fix" })).toBeNull();
    expect(screen.getByText("Fixes show here once it's accepted.")).toBeTruthy();
  });

  it("offers each fix once accepted, runs it as its command, and says so", async () => {
    render(<VerificationLine verification={record} runId="R2" fixable />);
    fireEvent.click(screen.getByRole("button", { expanded: false }));
    expect(screen.getAllByRole("button", { name: "Fix" })).toHaveLength(1);
    expect(screen.getByText("No variable has this color")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Fix" }));
    expect(run).toHaveBeenCalledWith({ command: "variable.bind", args: fix.args });
    await waitFor(() => expect(screen.getByText("Fixed")).toBeTruthy());
  });
});

it("keeps fix receipts through a refetch but retires them on file change, including late replies", async () => {
  useEditor.getState().setFile("P", "before");
  let finish!: () => void;
  run.mockImplementationOnce(() => new Promise(resolve => { finish = () => resolve({ select: [] }); }));
  const item = () => <VerificationLine verification={structuredClone(record)} runId="same" fixable />;
  const { rerender } = render(item());
  fireEvent.click(screen.getByRole("button", { expanded: false }));
  const apply = () => fireEvent.click(screen.getByRole("button", { name: "Fix" }));
  apply();
  await act(async () => {
    useEditor.getState().setFile("P", "after");
    finish();
  });
  expect(screen.queryByText("Fixed")).toBeNull();
  apply();
  await screen.findByText("Fixed");
  rerender(item());
  expect(screen.queryByRole("button", { name: "Fix" })).toBeNull();
  act(() => useEditor.getState().setFile("P", "return"));
  expect(screen.getByRole("button", { name: "Fix" })).toBeTruthy();
});
