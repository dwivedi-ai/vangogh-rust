import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

const session = (id: string, state: "running" | "review" | "applied", pending: number, updatedAt: string, name = id) =>
  ({ id, name, projectId: "P", projectName: "Fern Rail checkout", state, pending, fileIds: ["F"], updatedAt });
let sessions: ReturnType<typeof session>[] = [];
const runs = [{ runId: "R1", fileId: "F", status: "awaitingReview", createdAt: "t0", finishedAt: "t1" }];
vi.mock("../../api/queries", () => ({
  useAllSessions: () => ({ data: sessions }),
  useSession: () => ({ data: { runs } }),
  useFile: () => ({ data: { name: "Payment" } }),
}));
vi.mock("../../navigation", () => ({
  Link: ({ children, to, params: _params, search: _search, ...rest }: { children: ReactNode; to: string } & Record<string, unknown>) =>
    <a href={to} {...rest}>{children}</a>,
}));

const { ActiveSessions } = await import("../ActiveSessions");

afterEach(() => { sessions = []; runs[0]!.runId = "R1"; });

describe("ActiveSessions (Home · Ready for review, 7:91)", () => {
  it("shows waiting reviews only, oldest first, each with the same primary key", () => {
    sessions = [
      session("Run", "running", 0, "2026-12-15T09:00:00Z", "Update the order summary"),
      session("New", "review", 1, "2026-12-15T08:00:00Z", "How tall are the buttons?"),
      session("Old", "review", 3, "2026-12-15T07:00:00Z", "Make the pay button feel more trustworthy"),
      session("Done", "applied", 0, "2026-12-15T06:00:00Z"),
    ];
    const { container } = render(<ActiveSessions />);
    const cards = [...container.querySelectorAll(".review-card")];
    expect(cards.map((c) => c.querySelector("h3")!.textContent)).toEqual(["Make the pay button feel more trustworthy", "How tall are the buttons?"]);
    expect(screen.getByRole("link", { name: "Review 3 suggestions" }).dataset.variant).toBe("primary");
    expect(screen.getByRole("link", { name: "Review 1 suggestion" }).dataset.variant).toBe("primary");
    expect(cards[0]!.textContent).toContain("Fern Rail checkout  /  Payment");
    // The count is plain text beside the heading; everything fits, so no pager.
    expect(screen.getByRole("heading", { name: "Ready for review 2" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Next sessions" })).toBeNull();
    expect(screen.getByRole("link", { name: "All sessions" }).getAttribute("href")).toBe("/sessions");
  });

  it("pages through more reviews than fit", () => {
    sessions = ["A", "B", "C"].map((id, i) => session(id, "review", 1, `2026-12-15T0${i}:00:00Z`));
    const { container } = render(<ActiveSessions />);
    const titles = () => [...container.querySelectorAll(".review-card h3")].map((h) => h.textContent);
    expect(titles()).toEqual(["A", "B"]);
    expect((screen.getByRole("button", { name: "Previous sessions" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Next sessions" }));
    expect(titles()).toEqual(["C"]);
  });

  it("shows the whole screen the waiting suggestion changes, once it decodes", async () => {
    const natural = vi.spyOn(HTMLImageElement.prototype, "naturalWidth", "get").mockReturnValue(40);
    vi.spyOn(HTMLImageElement.prototype, "naturalHeight", "get").mockReturnValue(80);
    Object.defineProperty(HTMLImageElement.prototype, "decode", { configurable: true, value: vi.fn(() => Promise.resolve()) });
    // Use a fresh URL. Earlier cases already started decoding R1 without a mock.
    runs[0]!.runId = "R2";
    sessions = [session("A", "review", 2, "2026-12-15T07:00:00Z")];
    const { container } = render(<ActiveSessions />);
    await waitFor(() => expect(container.querySelector(".review-card__shot")).not.toBeNull());
    expect(container.querySelector(".review-card__shot")!.getAttribute("src")).toBe("/api/files/F/thumbnail?proposal=R2&v=t1&screen=true");
    expect(container.querySelector(".session-art")!.getAttribute("data-shape")).toBe("portrait");
    natural.mockRestore();
    delete (HTMLImageElement.prototype as { decode?: unknown }).decode;
  });

  it("removes the whole region when nothing waits", () => {
    sessions = [session("Run", "running", 0, "2026-12-15T09:00:00Z")];
    const { container } = render(<ActiveSessions />);
    expect(container.innerHTML).toBe("");
  });
});
