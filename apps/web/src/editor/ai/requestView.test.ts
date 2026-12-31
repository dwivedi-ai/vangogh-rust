import { describe, expect, it } from "vitest";
import { requestView } from "../../adapters/requests";

const labels = (list: { label: string }[]) => list.map((d) => d.label);

describe("requestView", () => {
  it.each([undefined, null, "Codex", "Claude Code", "anthropic", "constructor"])("never derives a presenter from a label, method or missing provider (%s)", (provider) => {
    for (const method of ["claude/projectTrust", "item/commandExecution/requestApproval", "item/tool/requestUserInput"]) {
      expect(requestView(method, { path: "/test", command: "sample" }, provider)).toMatchObject({
        title: "Unrecognized request", attention: "review", form: "custom", lead: [], more: [], unusual: [],
      });
    }
  });

  it("keeps the verification response scoped to its adapter", () => {
    const v = requestView("mcpServer/elicitation/request", { mode: "openai/userVerification" }, "codex");
    expect(v.title).toBe("Verify your identity?");
    expect(v.lead).toEqual([{ label: "Decline", result: { action: "decline", content: null, _meta: null } }]);
  });

  it("leads a command with one-time decisions and keeps session grants and Cancel below", () => {
    const v = requestView("item/commandExecution/requestApproval", { command: "pnpm test", cwd: "/w", reason: "Check the build." }, "codex");
    expect(v.title).toBe("Run this command?");
    expect(v.literal).toBe("pnpm test");
    expect(v.consequence).toContain("Runs in /w.");
    expect(v.lead.map((d) => d.result)).toEqual([{ decision: "decline" }, { decision: "accept" }]);
    expect(v.more.map((d) => d.result)).toEqual([{ decision: "acceptForSession" }, { decision: "cancel" }]);
  });

  it("offers only what the protocol offered and keeps unknown decisions aside", () => {
    const odd = { acceptWithExecpolicyAmendment: { execpolicy_amendment: ["git"] } };
    const v = requestView("item/commandExecution/requestApproval", { command: "git status", availableDecisions: ["decline", "accept", odd] }, "codex");
    expect(v.more).toEqual([]);
    expect(v.unusual.map((d) => d.details)).toEqual([odd]);
    expect(v.unusual.map((d) => d.result)).toEqual([{ decision: odd }]);
  });

  it("keeps future decision names that match object properties available for review", () => {
    const v = requestView("item/commandExecution/requestApproval", { availableDecisions: ["constructor", "decline"] }, "codex");
    expect(labels(v.lead)).toEqual(["Decline"]);
    expect(v.unusual).toHaveLength(1);
    expect(v.unusual[0]).toMatchObject({ details: "constructor", result: { decision: "constructor" } });
  });

  it("names input to a running command", () => {
    const v = requestView("item/commandExecution/requestApproval", { kind: "writeStdin", command: "y" }, "codex");
    expect(v.title).toBe("Send input to the running command?");
  });

  it("leads a file change without its patch with Decline only", () => {
    const v = requestView("item/fileChange/requestApproval", { reason: "Save it", grantRoot: "/w" }, "codex");
    expect(v.title).toBe("File changes missing");
    expect(labels(v.lead)).toEqual(["Decline"]);
    expect(v.hideMore).toBe(true);
    expect(v.warning).toContain("did not include the file changes");
  });

  it("lists the paths of a file change", () => {
    const v = requestView("item/fileChange/requestApproval", { changes: [{ path: "a.txt" }, { path: "b.txt" }] }, "codex");
    expect(v.literal).toBe("a.txt, b.txt");
    expect(v.warning).toBeUndefined();
  });

  it("scopes permission grants to the turn first and the session below", () => {
    const v = requestView("item/permissions/requestApproval", { permissions: { network: { enabled: true } } }, "codex");
    expect(labels(v.lead)).toEqual(["Decline", "Allow for this turn"]);
    expect(labels(v.more)).toEqual(["Allow for this session"]);
  });

  it("refuses to offer approval for an incomplete Claude tool request", () => {
    const v = requestView("claude/canUseTool", {}, "claude-adapter");
    expect(labels(v.lead)).toEqual(["Decline"]);
    expect(v.warning).toBeTruthy();
  });

  it("titles a single question with its text and counts several", () => {
    const one = requestView("item/tool/requestUserInput", { questions: [{ id: "a", question: "Which one?" }] }, "codex");
    expect(one.title).toBe("Which one?");
    expect(one.form).toBe("questions");
    const two = requestView("item/tool/requestUserInput", { questions: [{ id: "a", question: "A?" }, { id: "b", question: "B?" }] }, "codex");
    expect(two.title).toBe("Codex has 2 questions");
  });

  it("falls back to the raw method for an unknown request", () => {
    const v = requestView("item/future/request", { x: 1 }, "codex");
    expect(v.title).toBe("Unrecognized request");
    expect(v.literal).toBe("item/future/request");
    expect(v.form).toBe("custom");
  });
});
