import { act, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { SessionInfo } from "../../api/types";
import { filterSessions, sessionSummary } from "../../lib/sessions";
import { caughtErrors, ErrorBoundary } from "../ErrorBoundary";

// P2.2.5: the Sessions panel once vanished until a reload. Whatever breaks a panel's render now
// shows an inline error with Try again (and is logged), and session data with missing fields
// doesn't break the list.

let fail = true;
function Flaky() {
  if (fail) throw new Error("run.info is undefined");
  return <p>Sessions list</p>;
}

describe("ErrorBoundary", () => {
  it("shows what broke, logs it, and Try again re-renders", () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    fail = true;
    render(
      <ErrorBoundary label="Sessions">
        <Flaky />
      </ErrorBoundary>,
    );
    expect(screen.getByRole("alert").textContent).toContain("Couldn't show Sessions");
    expect(screen.getByRole("alert").textContent).toContain("run.info is undefined");
    expect(caughtErrors.at(-1)).toMatchObject({ where: "Sessions", message: "run.info is undefined" });
    expect(log.mock.calls.some((c) => String(c[0]).includes("Sessions failed to render"))).toBe(true);
    fail = false;
    act(() => fireEvent.click(screen.getByRole("button", { name: "Try again" })));
    expect(screen.getByText("Sessions list")).toBeTruthy();
    log.mockRestore();
  });

  it("resets when its reset keys change (another section, another file)", () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    fail = true;
    const { rerender } = render(
      <ErrorBoundary label="Layers" resetKeys={["a"]}>
        <Flaky />
      </ErrorBoundary>,
    );
    expect(screen.getByRole("alert")).toBeTruthy();
    fail = false;
    rerender(
      <ErrorBoundary label="Layers" resetKeys={["b"]}>
        <Flaky />
      </ErrorBoundary>,
    );
    expect(screen.getByText("Sessions list")).toBeTruthy();
    log.mockRestore();
  });
});

const session = (over: Partial<SessionInfo>): SessionInfo => ({
  id: "S",
  projectId: "P",
  name: "Session",
  createdAt: "2026-10-08T08:00:00Z",
  updatedAt: "2026-10-08T08:00:00Z",
  archived: false,
  forkOf: null,
  state: "idle",
  runCount: 1,
  pending: 0,
  fileIds: ["F"],
  lastPrompt: null,
  context: null,
  continuedFrom: null,
  continuedIn: null,
  ...over,
});

describe("session list helpers", () => {
  it("keeps sessions whose fields are missing or odd (comment sessions, reverted runs)", () => {
    const all = [
      session({ id: "1", name: "Comment: make this green", state: "idle" }),
      session({ id: "2", name: "Comment: change it back to blue", archived: undefined as unknown as boolean }),
      session({ id: "3", name: undefined as unknown as string, lastPrompt: "I want you to make the sign in page more like iOS" }),
      session({ id: "4", name: "Old", archived: true }),
    ];
    expect(filterSessions(all, "", false).map((s) => s.id)).toEqual(["1", "2", "3"]);
    expect(filterSessions(all, "", true).map((s) => s.id)).toEqual(["4"]);
    expect(filterSessions(all, "ios", false).map((s) => s.id)).toEqual(["3"]);
    expect(filterSessions(all, "  COMMENT ", false).map((s) => s.id)).toEqual(["1", "2"]);
  });

  it("summarizes states", () => {
    expect(sessionSummary(session({ state: "review", pending: 2 }))).toBe("2 to review");
    expect(sessionSummary(session({ state: "applied", runCount: 3 }))).toBe("applied · 3 runs");
    expect(sessionSummary(session({ runCount: 0 }))).toBe("no messages yet");
    expect(sessionSummary(session({ runCount: undefined as unknown as number }))).toBe("no messages yet");
  });
});
