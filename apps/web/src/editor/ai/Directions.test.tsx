import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { RunInfo, RunStatus } from "@vangogh/engine";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api } from "../../api";
import { useEditor } from "../store";
import { DirectionQueue, DirectionsDialog } from "./Directions";
import { askAi } from "./runs";

let connected: boolean;
let deleted: boolean;
vi.mock("./runs", () => ({ askAi: vi.fn(async () => "first") }));
vi.mock("../doc/useFileSync", () => ({
  useDoc: (select: (s: unknown) => unknown) => select({
    status: connected ? "open" : "reconnecting",
    doc: { get: () => deleted ? undefined : ({ name: "Checkout" }) },
  }),
}));

const queue = { afterRunId: "first", prompt: "Direction B\nAiry", fileId: "F", revision: "reviewed-inputs" };
const interrupted = "Review the saved request before continuing.";
function first(status: RunStatus): RunInfo {
  return {
    runId: "first", provider: "codex", model: "mini", effort: "high", requestedModel: "codex-default",
    projectId: "P", sessionId: "S", mode: "suggest", status, scope: ["1:1"], images: ["original-image"],
    requestedBy: 7, createdAt: "", gate: null, summary: null, error: null, skill: null, session: null,
    prompt: "Direction A\nDense", usage: { inputTokens: 5, outputTokens: 3 }, finishedAt: null, stepCount: 0,
  };
}
const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const client = new QueryClient();
function ui(status: RunStatus, issue?: string, fileId = "F", sessionId = "S") {
  return <QueryClientProvider client={client}>
    <DirectionQueue queue={{ ...queue, issue }} fileId={fileId} projectId="P" sessionId={sessionId} first={first(status)} />
  </QueryClientProvider>;
}

beforeEach(() => {
  vi.clearAllMocks();
  connected = true;
  deleted = false;
  useEditor.setState({ fileId: "F", projectId: "P", activeSessionId: "S", reviewPanel: false });
  vi.spyOn(api, "resumeDirection").mockResolvedValue({ runId: "second", sessionId: "S" });
  vi.spyOn(api, "cancelDirection").mockResolvedValue(undefined);
});
afterEach(() => {
  vi.restoreAllMocks();
  client.clear();
});

it("submits both distinct briefs and the frozen scope and images as one Suggest request", async () => {
  const onStart = vi.fn();
  const onClose = vi.fn();
  render(<DirectionsDialog text="Make a card" target="this scope" scope={["1:1"]} images={["hash"]} onStart={onStart} onClose={onClose} />);
  fireEvent.change(screen.getByLabelText("Direction A"), { target: { value: "Dense" } });
  fireEvent.change(screen.getByLabelText("Direction B"), { target: { value: "Dense" } });
  expect(screen.getByRole("alert").textContent).toContain("different");
  fireEvent.change(screen.getByLabelText("Direction B"), { target: { value: "Airy" } });
  click("Try 2 directions");
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(askAi).toHaveBeenCalledExactlyOnceWith({
    prompt: "Direction A\nDense", nextDirection: "Direction B\nAiry", scope: ["1:1"], images: ["hash"],
    suggestOnly: true, onSent: onStart,
  });
  expect(api.resumeDirection).not.toHaveBeenCalled();
});

it("cancels exactly the queued request while A is running", async () => {
  render(ui("running"));
  click("Cancel B");
  await waitFor(() => expect(api.cancelDirection).toHaveBeenCalledExactlyOnceWith("P", "S", "first"));
  expect(api.resumeDirection).not.toHaveBeenCalled();
});

it.each(["cancelled", "failed", "rejected", "applied", "awaitingReview", "completed"] as const)(
  "never replays B from the browser when A is %s, including after reconnect", (status) => {
    const view = render(ui("running"));
    connected = false;
    view.rerender(ui(status, interrupted));
    expect(screen.getByRole("button", { name: "Review B" }).hasAttribute("disabled")).toBe(true);
    connected = true;
    view.rerender(ui(status, interrupted));
    expect(api.resumeDirection).not.toHaveBeenCalled();
    expect(askAi).not.toHaveBeenCalled();
  },
);

it("requires reviewing the original provider, scope and attachments before explicit resume", async () => {
  render(ui("failed", interrupted));
  click("Review B");
  // Q-04 879:57: the agent on the content edge, its model and effort on the right edge of the same fact row.
  const agent = screen.getByText("Codex", { selector: "dt" });
  expect(agent.parentElement!.querySelector("dd")!.textContent).toBe("mini · high effort");
  expect(screen.getByText(/Checkout \(1:1\)/)).toBeTruthy();
  expect(screen.getByAltText("Original image 1").getAttribute("src")).toBe("/api/files/F/blobs/original-image");
  click("Back");
  expect(api.resumeDirection).not.toHaveBeenCalled();
  click("Review B");
  click("Start direction B");
  await waitFor(() => expect(api.resumeDirection).toHaveBeenCalledExactlyOnceWith("P", "S", "first", "reviewed-inputs"));
  expect(useEditor.getState()).toMatchObject({ reviewPanel: true, reviewRunId: "second" });
  expect(askAi).not.toHaveBeenCalled();
});

it("refuses to expand the request when an original scope layer is missing", () => {
  deleted = true;
  render(ui("failed", interrupted));
  click("Review B");
  expect(screen.getByRole("alert").textContent).toContain("missing layers");
  expect(screen.getByRole("button", { name: "Start direction B" }).hasAttribute("disabled")).toBe(true);
  expect(api.resumeDirection).not.toHaveBeenCalled();
});

it("navigates to the original file and never sends against another session", () => {
  const view = render(ui("failed", interrupted, "other"));
  expect(screen.getByRole("link", { name: "Open file" }).getAttribute("href")).toBe("/files/F?session=S");
  expect(screen.queryByText("Review B")).toBeNull();
  view.rerender(ui("failed", interrupted, "F", "other"));
  expect(screen.getByRole("button", { name: "Review B" }).hasAttribute("disabled")).toBe(true);
  expect(api.resumeDirection).not.toHaveBeenCalled();
});

it("surfaces server refusals and keeps the request for an explicit retry", async () => {
  vi.mocked(api.resumeDirection).mockRejectedValueOnce(new Error("Agent unavailable"));
  render(ui("cancelled", interrupted));
  click("Review B");
  click("Start direction B");
  expect((await screen.findByRole("alert")).textContent).toBe("Agent unavailable");
  expect(api.resumeDirection).toHaveBeenCalledTimes(1);
  expect(screen.getByRole("dialog")).toBeTruthy();
});

it("does not move the review panel if the designer switched conversations before the reply", async () => {
  let finish!: () => void;
  vi.mocked(api.resumeDirection).mockReturnValueOnce(new Promise((resolve) => {
    finish = () => resolve({ runId: "second", sessionId: "S" });
  }));
  render(ui("failed", interrupted));
  click("Review B");
  click("Start direction B");
  await waitFor(() => expect(api.resumeDirection).toHaveBeenCalledTimes(1));
  useEditor.setState({ activeSessionId: "another" });
  await act(async () => finish());
  expect(useEditor.getState()).toMatchObject({ reviewPanel: false, activeSessionId: "another" });
});
