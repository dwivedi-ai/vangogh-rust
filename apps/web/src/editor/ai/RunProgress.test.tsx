import type { RunInfo } from "@vangogh/engine";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { AiStatus } from "../../api/types";
import { RunProgress } from "./RunProgress";

let status: Partial<AiStatus> | undefined;
vi.mock("../../api/queries", async (orig) => ({ ...(await orig<object>()), useAiStatus: () => ({ data: status }) }));
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date("2026-01-15T12:00:00Z"));
});
afterEach(() => vi.useRealTimers());
afterEach(cleanup);

const line = (provider?: string) => {
  render(<RunProgress info={{ stepCount: 3, createdAt: new Date(Date.now() - 5000).toISOString(), provider } as RunInfo} />);
  return screen.getByRole("timer").textContent;
};

/** With one agent installed the server reports it alone, without a list of agents. */
it("finds the allowance of the only agent", () => {
  status = { provider: "codex", usage: { fiveHour: 0.42 } };
  expect(line("codex")).toBe("3 steps · 5s · 5-hour 42% used");
});

it("never shows one agent's allowance for another", () => {
  status = { provider: "codex", usage: { fiveHour: 0.42 } };
  expect(line("external")).toBe("3 steps · 5s");
  cleanup();
  status = { ...status, runtimes: { "claude-adapter": { usage: { fiveHour: 0.1 } } as unknown as AiStatus } };
  expect(line("claude-adapter")).toBe("3 steps · 5s · 5-hour 10% used");
});
