import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { api } from "../../api";
import { WorkingNoteDialog } from "../WorkingNoteDialog";

afterEach(() => vi.restoreAllMocks());

it("shares an agent-authored note only after review and protects an edit across tabs", async () => {
  const note = { thread: "S", text: "First", revision: "rev1", provider: "codex" };
  vi.spyOn(api, "workingNote").mockResolvedValueOnce(note).mockResolvedValue({ ...note, revision: "rev2", text: "Second" });
  const save = vi.spyOn(api, "saveWorkingNote").mockRejectedValueOnce(new Error("Conflict"))
    .mockResolvedValue({ ...note, revision: "rev3", provider: null, text: "Second" });
  const close = vi.fn();
  render(<QueryClientProvider client={new QueryClient()}>
    <WorkingNoteDialog projectId="P" session={{ id: "S", name: "Checkout" }} readOnly={false} close={close} />
  </QueryClientProvider>);
  const draft = await screen.findByDisplayValue("First");
  expect(screen.getByText(/Written by Codex/)).toBeTruthy();
  expect(save).not.toHaveBeenCalled();
  fireEvent.change(draft, { target: { value: "Mine" } });
  fireEvent.click(screen.getByText("Save and share"));
  await screen.findByText("Second");
  expect(save).toHaveBeenCalledWith("P", "S", { text: "Mine", revision: "rev1" });
  expect(screen.getByDisplayValue("Mine")).toBeTruthy();
  expect(close).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Use latest note"));
  fireEvent.click(screen.getByText("Save and share"));
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
  expect(save).toHaveBeenLastCalledWith("P", "S", { text: "Second", revision: "rev2" });
});
