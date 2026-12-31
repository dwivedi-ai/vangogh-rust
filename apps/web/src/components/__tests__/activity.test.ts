import { describe, expect, it } from "vitest";
import type { ActivityItem } from "../../api";
import { activityCsv } from "../ActivityList";

describe("activity export", () => {
  it("writes one CSV row per item, quoting commas, quotes and newlines", () => {
    const items: ActivityItem[] = [
      {
        kind: "run", id: "R", projectId: "P", projectName: "Shop", fileId: "F", fileName: "Cart", at: "2026-10-08T10:00:00Z", canRevert: true,
        run: { runId: "R", prompt: 'Make it "pop", please', skill: null, mode: "suggest", gate: null, scope: [], requestedBy: 1, status: "applied", summary: "Line 1\nLine 2", error: null, sessionId: null, session: null, model: "sonnet", provider: "claude-adapter", requestedModel: "alias", effort: "high", usage: { inputTokens: 10, outputTokens: 5 }, stepCount: 2, createdAt: "", finishedAt: null },
      },
      { kind: "comment", id: "T", projectId: "P", projectName: "Shop", fileId: "F", fileName: null, at: "2026-10-08T09:00:00Z", author: "Ada", body: "ok", resolved: false, replies: 0 },
    ];
    const csv = activityCsv(items).trim().split("\n");
    expect(csv[0]).toBe("kind,at,project,file,status,prompt_or_comment,summary,model,input_tokens,output_tokens,author,provider,requested_model,reasoning_effort");
    expect(csv[1]).toBe('run,2026-10-08T10:00:00Z,Shop,Cart,applied,"Make it ""pop"", please","Line 1');
    expect(csv[2]).toContain("sonnet,10,5,,claude-adapter,alias,high");
    expect(csv.at(-1)).toBe("comment,2026-10-08T09:00:00Z,Shop,,open,ok,,,,,Ada,,,");
  });
});
