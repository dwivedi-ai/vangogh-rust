import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import type { AiPolicy } from "./types";

// The server answers each PUT later, in order; record what it was sent.
const sent: AiPolicy[] = [];
const answers: (() => void)[] = [];
vi.mock("./index", () => ({
  api: {
    setAiPolicy: (_: string, p: AiPolicy) =>
      new Promise<AiPolicy>((resolve) => {
        sent.push(p);
        answers.push(() => resolve(p));
      }),
  },
}));

const { useSetAiPolicy } = await import("./queries");

describe("useSetAiPolicy (H1 U13)", () => {
  it("two quick changes both stick: optimistic, each sent on top of the other", async () => {
    const qc = new QueryClient();
    const start: AiPolicy = { allowApply: true, maxScope: "file", confirmDeletesFrom: 10, readScope: "file", researchWeb: true };
    qc.setQueryData(["ai-policy", "P1"], start);
    const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={qc}>{children}</QueryClientProvider>;
    const { result } = renderHook(() => useSetAiPolicy("P1"), { wrapper });
    act(() => {
      result.current.mutate({ allowApply: false });
      result.current.mutate({ maxScope: "selection" });
    });
    // Shown at once.
    await waitFor(() => expect(qc.getQueryData(["ai-policy", "P1"])).toMatchObject({ allowApply: false, maxScope: "selection" }));
    await waitFor(() => expect(sent).toHaveLength(1));
    act(() => answers.shift()!());
    await waitFor(() => expect(sent).toHaveLength(2));
    act(() => answers.shift()!());
    await waitFor(() => expect(qc.isMutating()).toBe(0));
    // Was: the second PUT carried the policy from before the first change, reverting it.
    expect(sent.at(-1)).toMatchObject({ allowApply: false, maxScope: "selection" });
    expect(qc.getQueryData(["ai-policy", "P1"])).toMatchObject({ allowApply: false, maxScope: "selection" });
  });
});
