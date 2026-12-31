import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { TooltipProvider } from "@vangogh/ui";
import type { RunState } from "@vangogh/engine";
import { afterEach, expect, it, vi } from "vitest";
import { api } from "../../api";
import { useAttention } from "./attention";
import { presentRequest } from "./requestView";
import { AttentionPill } from "./AttentionPill";
import { ComposerAttachments } from "./ComposerAttachments";
import { ComposerStop } from "./ComposerSend";
import { useComposerDraft } from "./composerImages";
import { PauseAiDialog } from "./PauseAi";

const stop = vi.hoisted(() => vi.fn(async () => true));
vi.mock("./runs", () => ({ stopRun: stop }));
vi.mock("../paint/images", () => ({ currentImageFile: () => "F" }));

afterEach(() => {
  vi.restoreAllMocks();
  stop.mockClear();
  useComposerDraft.getState().clear();
  useAttention.setState({ waiting: {}, focus: null });
});

const running = { info: { runId: "R", provider: "codex", status: "running" } } as unknown as RunState;

it("names the running worker on Stop when the next request goes elsewhere, and waits once stopping", async () => {
  render(<TooltipProvider><ComposerStop run={running} nextDiffers /></TooltipProvider>);
  fireEvent.click(screen.getByRole("button", { name: "Stop Codex" }));
  const button = await screen.findByRole("button", { name: /Stopping…/ });
  expect(button.hasAttribute("disabled")).toBe(true);
  fireEvent.click(button);
  expect(stop).toHaveBeenCalledExactlyOnceWith("R");
});

it("offers Stop again when the stop request fails", async () => {
  stop.mockResolvedValueOnce(false);
  render(<TooltipProvider><ComposerStop run={running} nextDiffers={false} /></TooltipProvider>);
  fireEvent.click(screen.getByRole("button", { name: "Stop" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "Stop" }).hasAttribute("disabled")).toBe(false));
});

it("retries a failed image in place without touching the draft", async () => {
  const upload = vi.spyOn(api, "uploadBlob").mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce({ hash: "h".repeat(64) } as never);
  URL.createObjectURL ??= () => "blob:x";
  URL.revokeObjectURL ??= () => undefined;
  const file = new File(["x"], "shot.png", { type: "image/png" });
  useComposerDraft.getState().edit("O", { text: "Keep me" });
  useComposerDraft.getState().add("O", "F", [file]);
  await waitFor(() => expect(useComposerDraft.getState().images[0]?.failed).toBe(true));
  const { rerender } = render(<ComposerAttachments images={useComposerDraft.getState().images} textOnly={false} />);
  expect(screen.getByText("Failed")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry “shot.png”" }));
  await waitFor(() => expect(useComposerDraft.getState().images[0]?.hash).toBe("h".repeat(64)));
  rerender(<ComposerAttachments images={useComposerDraft.getState().images} textOnly={false} />);
  expect(screen.queryByText("Failed")).toBeNull();
  expect(upload).toHaveBeenCalledTimes(2);
  expect(useComposerDraft.getState().images).toHaveLength(1);
  expect(useComposerDraft.getState().drafts.O?.text).toBe("Keep me");
});

it("confirms Pause AI with what stops and what stays", () => {
  const confirm = vi.fn();
  const close = vi.fn();
  render(<PauseAiDialog impact={{ sessions: [{ id: "S", name: "Payment", project: "Shop", provider: "codex" }], unlisted: 0 }} close={close} confirm={confirm} />);
  expect(screen.getByText("One AI task is active in this workspace.")).toBeTruthy();
  expect(screen.getByText("Payment · Codex")).toBeTruthy();
  expect(screen.getByText(/edits made so far come back for review.*unsent drafts stay/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Keep running" }));
  expect(close).toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Pause AI" }));
  expect(confirm).toHaveBeenCalled();
});

it("shows a waiting decision above running and opens the oldest one", () => {
  render(<TooltipProvider><AttentionPill /></TooltipProvider>);
  expect(screen.queryByRole("button")).toBeNull();
  const request = presentRequest({ id: "q1", method: "claude/canUseTool", params: {} }, "claude-adapter");
  act(() => useAttention.getState().report("R", [request]));
  fireEvent.click(screen.getByRole("button", { name: "Needs permission" }));
  expect(useAttention.getState().focus).toBe("R/q1");
});
