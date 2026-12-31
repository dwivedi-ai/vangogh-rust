import { act, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

// The projects query, refetched (new data) while the dialog is open.
let projects = { data: [{ id: "P1", name: "One" }], isSuccess: true };
vi.mock("../../api/queries", () => ({
  useProjects: () => projects,
  useCreateFile: () => ({ mutate: vi.fn(), isPending: false }),
  useCreateProject: () => ({ mutate: vi.fn(), isPending: false }),
}));
vi.mock("../../navigation", () => ({ useNavigate: () => vi.fn() }));

const { NewFileDialog } = await import("../CreateDialogs");
const { useApp } = await import("../../state/app");

describe("NewFileDialog (H1 U12)", () => {
  it("keeps what was typed when the projects refetch while it's open; resets when it opens again", () => {
    const view = render(<NewFileDialog />);
    act(() => useApp.getState().openNewFile());
    const name = screen.getByRole("textbox") as HTMLInputElement;
    fireEvent.change(name, { target: { value: "Checkout" } });
    // Refetch-on-focus: equal data, new objects. Was: the name was wiped.
    projects = { data: [{ id: "P1", name: "One" }, { id: "P2", name: "Two" }], isSuccess: true };
    view.rerender(<NewFileDialog />);
    expect((screen.getByRole("textbox") as HTMLInputElement).value).toBe("Checkout");
    act(() => useApp.getState().closeNewFile());
    act(() => useApp.getState().openNewFile());
    expect((screen.getByRole("textbox") as HTMLInputElement).value).toBe("");
  });
});
