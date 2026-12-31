import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

let health: Record<string, unknown> = {};
vi.mock("../../api/queries", () => ({ useHealth: () => health }));

const { ServerGate } = await import("../ServerGate");

const app = () =>
  render(
    <ServerGate>
      <p>the editor</p>
    </ServerGate>,
  );

describe("ServerGate (H1 U4)", () => {
  it("blocks until the server first answers", () => {
    health = { isPending: false, isSuccess: false, isError: true, data: undefined, refetch: vi.fn() };
    app();
    expect(screen.queryByText("the editor")).toBeNull();
    expect(screen.getByRole("alert").textContent).toContain("Start the local server");
  });

  it("after that, a failed check keeps the app mounted under a banner", () => {
    // TanStack Query keeps the last good data when a refetch fails.
    health = { isPending: false, isSuccess: false, isError: true, data: { ok: true, version: "0.1.0" }, isFetching: false, refetch: vi.fn() };
    app();
    expect(screen.getByText("the editor")).toBeTruthy(); // was: unmounted (editor, dialogs, drafts lost)
    expect(screen.getByRole("status").textContent).toContain("isn't answering");
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
