import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { TooltipProvider } from "@vangogh/ui";
import { afterEach, expect, it, vi } from "vitest";
import { api } from "../../api";
import { AttentionPill } from "./AttentionPill";
import { NativeRequests, SessionRequests } from "./NativeRequests";

let provider = "codex";
vi.mock("../doc/useFileSync", () => ({
  sameItems: Object.is,
  useActivity: (selector: (s: unknown) => unknown) => selector({
    runs: new Map(["A", "B", "C"].map((runId) => [runId, { info: {
      runId, provider: runId === "B" ? provider : "codex", sessionId: "S", prompt: "Task " + runId,
      status: runId === "C" ? "cancelled" : "running",
    } }])),
  }),
}));
vi.mock("./runs", () => ({ stopRun: vi.fn() }));

afterEach(() => vi.restoreAllMocks());

async function show(method: string, params: unknown, agent = "codex") {
  provider = agent;
  const read = vi.spyOn(api, "nativeRequests").mockImplementation(async (_file, runId) => runId === "B" ? [{ method, params, id: "1" }] : []);
  const reply = vi.spyOn(api, "nativeReply").mockResolvedValue(undefined);
  render(<QueryClientProvider client={new QueryClient()}><NativeRequests fileId="F" /></QueryClientProvider>);
  const name = agent === "claude-adapter" ? "Claude Code" : agent === "codex" ? "Codex" : agent;
  fireEvent.click(await screen.findByRole("button", { name: `${name} needs an answer · Task B` }));
  expect(read).not.toHaveBeenCalledWith("F", "C");
  expect(reply).not.toHaveBeenCalled();
  return reply;
}

it("shows the operation as inert text and limits decisions to what Codex offered", async () => {
  const reply = await show("item/commandExecution/requestApproval", { command: "echo '<img src=x>'", availableDecisions: ["cancel", "decline"] });
  expect(screen.getByText(/echo/, { selector: ".request-card__literal" }).querySelector("img")).toBeNull();
  expect(screen.queryByText("Allow once")).toBeNull();
  fireEvent.click(screen.getByText("Decline"));
  expect(reply).toHaveBeenCalledWith("F", "B", "1", { decision: "decline" });
});

it("keeps permission scope explicit and reports an expired callback without retrying", async () => {
  const reply = await show("item/permissions/requestApproval", { permissions: { network: { enabled: true }, fileSystem: null } });
  reply.mockRejectedValueOnce(new Error("Already answered"));
  fireEvent.click(screen.getByText("Allow for this turn"));
  expect(await screen.findByText("Already answered")).toBeTruthy();
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "B", "1", { permissions: { network: { enabled: true } }, scope: "turn" });
});

it("answers grouped questions together and does not automatically send the selected option", async () => {
  const reply = await show("item/tool/requestUserInput", { questions: [
    { id: "a", question: "Choose a color", options: [{ label: "Blue", description: "Sky" }] },
    { id: "b", question: "Which page?", options: null },
  ] });
  fireEvent.click(screen.getByText("Blue"));
  fireEvent.change(screen.getByLabelText("Which page?"), { target: { value: "Checkout" } });
  expect(reply).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Send answers"));
  expect(reply).toHaveBeenCalledWith("F", "B", "1", { answers: { a: { answers: ["Blue"] }, b: { answers: ["Checkout"] } } });
});

it.each(["codex", "claude-adapter"])("wraps explicit MCP form responses for %s and never fetches embedded URLs", async (agent) => {
  const fetch = vi.spyOn(globalThis, "fetch");
  const reply = await show("mcpServer/elicitation/request", { mode: "form", message: "https://example.invalid" }, agent);
  expect(fetch).not.toHaveBeenCalled();
  fireEvent.change(screen.getByRole("textbox"), { target: { value: '{"choice":2}' } });
  fireEvent.click(screen.getByText("Send to MCP server"));
  expect(reply).toHaveBeenCalledWith("F", "B", "1", { action: "accept", content: { choice: 2 }, _meta: null });
});

it.each([
  ["studio-local", "item/commandExecution/requestApproval", { command: "sample" }],
  ["claude-adapter", "item/commandExecution/requestApproval", { command: "sample" }],
  ["codex", "claude/projectTrust", { path: "/example" }],
  ["claude-adapter", "mcpServer/elicitation/request", { mode: "openai/userVerification" }],
  ["studio-local", "mcpServer/elicitation/request", { mode: "form" }],
] as const)("keeps %s's unregistered %s request inert and sends only the supplied JSON", async (agent, method, params) => {
  const reply = await show(method, params, agent);
  expect(screen.getByRole("dialog").textContent).toContain("Unrecognized request");
  expect(screen.queryByText(/Allow once|Allow for this session|Trust for this run|Decline/)).toBeNull();
  fireEvent.change(screen.getByLabelText("Native response · JSON"), { target: { value: '{"custom":"reply"}' } });
  fireEvent.click(screen.getByText("Send response"));
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "B", "1", { custom: "reply" });
});

it("uses the owning runtime for the attention pill, inline card and dialog", async () => {
  provider = "studio-local";
  vi.spyOn(api, "nativeRequests").mockImplementation(async (_file, runId) => runId === "B" ? [
    { id: "1", method: "item/tool/requestUserInput", params: { questions: [{ id: "q", question: "Test?" }] } },
    { id: "2", method: "mcpServer/elicitation/request", params: { mode: "form" } },
  ] : []);
  render(<QueryClientProvider client={new QueryClient()}>
    <NativeRequests fileId="F" />
    <SessionRequests fileId="F" sessionId="S" />
    <AttentionPill />
  </QueryClientProvider>, { wrapper: TooltipProvider });
  const pill = await screen.findByText(/2 questions|Needs .* · 2/);
  expect(pill.textContent).toBe("Needs review · 2");
  expect(screen.getByRole("heading", { name: "Unrecognized request" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Unrecognized request" })).toBeTruthy();
  expect(screen.queryByText("Send answers")).toBeNull();
  fireEvent.click(pill);
  expect((await screen.findByRole("dialog")).textContent).toContain("Unrecognized request");
});

it("isolates simultaneous identical callback IDs and methods by the run that owns each", async () => {
  provider = "studio-local";
  vi.spyOn(api, "nativeRequests").mockResolvedValue([
    { id: "same", method: "item/commandExecution/requestApproval", params: { command: "sample" } },
  ]);
  const reply = vi.spyOn(api, "nativeReply").mockResolvedValue(undefined);
  render(<QueryClientProvider client={new QueryClient()}><NativeRequests fileId="F" /></QueryClientProvider>);
  fireEvent.click(await screen.findByRole("button", { name: /studio-local needs an answer/ }));
  expect(screen.queryByText("Allow once")).toBeNull();
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.click(screen.getByRole("button", { name: /Codex needs an answer/ }));
  fireEvent.click(screen.getByText("Allow once"));
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "A", "same", { decision: "accept" });
});

it("offers a native JSON result even for unfamiliar callbacks", async () => {
  const reply = await show("future/request", { name: "test" });
  fireEvent.click(screen.getByText("Send response"));
  expect(screen.getByRole("alert").textContent).toBe("Enter valid JSON.");
  expect(reply).not.toHaveBeenCalled();
  fireEvent.change(screen.getByRole("textbox"), { target: { value: '{"response":[1]}' } });
  fireEvent.click(screen.getByText("Send response"));
  expect(reply).toHaveBeenCalledWith("F", "B", "1", { response: [1] });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

it("displays native file changes before accepting and does not treat Escape as approval", async () => {
  const reply = await show("item/fileChange/requestApproval", { changes: [{ path: "assets/reference.svg", diff: "+<svg />" }] });
  expect(screen.getByText(/assets\/reference.svg/, { selector: ".request-card__literal" })).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(reply).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: /Codex needs an answer/ }));
  fireEvent.click(screen.getByText("Allow once"));
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "B", "1", { decision: "accept" });
});

it("passes through the selected native amendment only after confirmation", async () => {
  const amendment = { acceptWithExecpolicyAmendment: { execpolicy_amendment: ["ls", "assets"] } };
  const reply = await show("item/commandExecution/requestApproval", { command: "ls assets", availableDecisions: [amendment, "decline"] });
  fireEvent.click(screen.getByText("Review additional decision"));
  expect(reply).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Apply this decision"));
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "B", "1", { decision: amendment });
});

it("skips a question without sending the entered secret", async () => {
  const reply = await show("item/tool/requestUserInput", { questions: [{ id: "q1", isSecret: true, question: "Optional passphrase?" }] });
  // A single question also titles the dialog.
  const input = screen.getByLabelText("Optional passphrase?", { selector: "input" });
  expect(input.getAttribute("type")).toBe("password");
  fireEvent.change(input, { target: { value: "private" } });
  fireEvent.click(screen.getByText("Skip"));
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "B", "1", { answers: {} });
});

it("does not solicit authentication tokens in a native response", async () => {
  const reply = await show("account/chatgptAuthTokens/refresh", {});
  expect(screen.getByText(/sign in through Codex/)).toBeTruthy();
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(reply).not.toHaveBeenCalled();
});

it.each([["Allow once", "accept"], ["Decline", "decline"]])("limits Claude tool approval to one decision (%s)", async (label, decision) => {
  const reply = await show("claude/canUseTool", {
    tool_name: "Write", input: { content: "<img src=x>", file_path: "assets/test.txt" },
    blocked_path: "protected", decision_reason: "Needs permission",
  }, "claude-adapter");
  // The literal operation, then why it was asked, both inert text.
  const operation = screen.getByText(/assets\/test.txt/, { selector: ".request-card__literal" });
  expect(operation.textContent).toContain("Write");
  const reason = screen.getByText(/Needs permission/, { selector: ".request-card__consequence" });
  expect(reason.textContent).toContain("protected");
  expect(screen.getByRole("dialog").querySelector("img")).toBeNull();
  expect(screen.queryByText("Allow for this session")).toBeNull();
  fireEvent.click(screen.getByText(label!));
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "B", "1", { decision });
});

it("only offers a decline when the Claude request is incomplete", async () => {
  await show("claude/canUseTool", { tool_name: "Write" }, "claude-adapter");
  expect(screen.queryByText("Allow once")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("Missing the tool name or its input");
});

it("separates plan approval from changes to future Claude permissions", async () => {
  const reply = await show("claude/canUseTool", {
    tool_name: "ExitPlanMode", input: { plan: "Replace the checkout button" },
    permission_suggestions: [{ type: "setMode", mode: "acceptEdits" }],
  }, "claude-adapter");
  expect(screen.getByText(/Replace the checkout button/, { selector: ".request-card__literal" })).toBeTruthy();
  expect(screen.queryByText("Allow once")).toBeNull();
  expect(reply).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Approve plan"));
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "B", "1", { decision: "accept" });
});

it("requires a separate, explicit project-trust decision for Claude Code", async () => {
  const reply = await show("claude/projectTrust", { path: "/disposable/Checkout", message: "No prior trust" }, "claude-adapter");
  expect(screen.getByText(/disposable\/Checkout/, { selector: ".request-card__literal" })).toBeTruthy();
  expect(screen.getByText(/No prior trust/, { selector: ".request-card__consequence" })).toBeTruthy();
  expect(screen.getByText(/Hooks can execute commands/)).toBeTruthy();
  expect(reply).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Trust for this run" }));
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "B", "1", { decision: "accept" });
});

it("cannot grant trust for an unspecified folder", async () => {
  const reply = await show("claude/projectTrust", { path: "" }, "claude-adapter");
  expect(screen.queryByText("Trust for this run")).toBeNull();
  fireEvent.click(screen.getByText("Decline"));
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "B", "1", { decision: "decline" });
});

it("preserves multi-select answers and allows changes before responding", async () => {
  const reply = await show("item/tool/requestUserInput", { questions: [
    { id: "0", question: "Which screens?", multiSelect: true, options: [{ label: "Phone" }, { label: "Tablet" }, { label: "Desktop" }] },
  ] }, "claude-adapter");
  for (const label of ["Phone", "Tablet", "Desktop", "Tablet"]) fireEvent.click(screen.getByText(label));
  expect(reply).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Send answers"));
  expect(reply).toHaveBeenCalledExactlyOnceWith("F", "B", "1", { answers: { 0: { answers: ["Phone", "Desktop"] } } });
});
