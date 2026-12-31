import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { api } from "../../api";
import { decisionContext, parseRemember, suggestDecision } from "./memory";
import { RememberAnswer } from "./RememberAnswer";

afterEach(() => vi.restoreAllMocks());

it("offers a labelled preference once, keeping its source and scope private until approved", async () => {
  const save = vi.spyOn(api, "changeGuidance");
  const view = <QueryClientProvider client={new QueryClient()}>
    <RememberAnswer answer={"Preference: Keep totals visible\nReason: Avoid surprises\nScope: Checkout\nEvidence: R-002"}
      projectId="P" fileId="F" runId="SUGGESTED" sessionId="S" scope={[]} />
  </QueryClientProvider>;
  const key = "vangogh.reviewedPreferences";
  localStorage.removeItem(key);
  const { unmount } = render(view);
  fireEvent.click(screen.getByRole("button", { name: "Review preference…" }));
  expect(screen.getByDisplayValue("Keep totals visible")).toBeTruthy();
  expect(screen.getByDisplayValue("Checkout")).toBeTruthy();
  expect(screen.getByDisplayValue("Thread S · Run SUGGESTED · File F · R-002")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  unmount();
  render(view);
  expect(screen.queryByText("Review preference…")).toBeNull();
  expect(screen.getByText("Remember…")).toBeTruthy();
  expect(save).not.toHaveBeenCalled();
  expect(localStorage.getItem(key)).not.toContain("Checkout");
  localStorage.removeItem(key);
});

it("requires an exact explicit command and preserves the complete decision", () => {
  expect(parseRemember("/remember")).toBe("");
  expect(parseRemember(" /Remember  Keep totals\nvisible ")).toBe("Keep totals\nvisible");
  expect(parseRemember("/remembered")).toBeNull();
  expect(parseRemember("Do you remember that?")).toBeNull();
  expect(parseRemember("Answer\n/remember this")).toBeNull();
});

it("ties the decision to the source file and thread and only scopes explicit layers", () => {
  expect(decisionContext("F", null, [])).toEqual({ source: "File F", scope: undefined });
  expect(decisionContext("F", "S", ["1:1", "1:2"])).toEqual({ source: "Thread S · File F", scope: "File F · Layers 1:1, 1:2" });
  expect(decisionContext("F", "S", Array(1200).fill("1:1")).scope).toContain("1190 more");
  const selection = Array.from({ length: 1200 }, (_, i) => "41:" + i);
  expect(decisionContext("F", "S", selection).layers).toEqual(selection);
});

it("suggests a standing preference without fabricating a reason", () => {
  expect(suggestDecision("Let me investigate.\n\nThe labels fit.").text).toBe("The labels fit.");
  expect(suggestDecision("Some ideas\n- Keep content readable")).toEqual({ text: "Keep content readable", reason: undefined });
});

it("requires explicit approval for answer suggestions and allows editing or dismissing", async () => {
  const save = vi.spyOn(api, "changeGuidance").mockResolvedValue({ brief: "", decisions: [] });
  const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
  render(<QueryClientProvider client={new QueryClient()}>
    <RememberAnswer answer={"Summary\nDecision: Show total\nReason: Avoid surprises"} projectId="P" fileId="F" runId="R" sessionId="S" scope={["1:2"]} />
  </QueryClientProvider>);
  click("Remember…");
  expect(screen.getByDisplayValue("Show total")).toBeTruthy();
  expect(screen.getByDisplayValue("Avoid surprises")).toBeTruthy();
  click("Cancel");
  expect(save).not.toHaveBeenCalled();
  click("Remember…");
  fireEvent.change(screen.getByLabelText("Decision"), { target: { value: "Always show total" } });
  expect(save).not.toHaveBeenCalled();
  click("Save decision");
  await waitFor(() => expect(save).toHaveBeenCalledExactlyOnceWith("P", {
    kind: "remember", decision: {
      text: "Always show total", reason: "Avoid surprises", scope: "File F · Layers 1:2", source: "Thread S · Run R · File F",
    },
  }));
});

it("keeps suggested labels separate from file, thread and layer identities", () => {
  render(<QueryClientProvider client={new QueryClient()}>
    <RememberAnswer answer={"Preference: Use icons\nReason: Easy scanning\nScope: Thread abc"}
      projectId="P" fileId="F" runId="suggested-thread" sessionId="S" scope={[]} />
  </QueryClientProvider>);
  fireEvent.click(screen.getByRole("button", { name: /Review preference|Remember/ }));
  expect(screen.getByDisplayValue("Applies to Thread abc")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
});
