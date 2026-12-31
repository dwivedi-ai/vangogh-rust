import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { TooltipProvider } from "@vangogh/ui";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { api, type AiStatus } from "../../api";
import { keys } from "../../api/queries";
import { useApp } from "../../state/app";
import { AgentSettings } from "../AgentSettings";

const codex: AiStatus = {
  provider: "codex", auth: "signed_out", version: "1.0", available: false, paused: false,
  message: "Sign in to Codex", defaultModel: "codex-default", usage: {}, usageWarning: null,
};
const claude: AiStatus = {
  ...codex, provider: "claude-adapter", auth: "subscription", message: "Requires API access",
};
const registry = { ...codex, runtimes: { codex, "claude-adapter": claude } };

function show(status: AiStatus = registry) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  qc.setQueryData(keys.aiStatus, status);
  vi.spyOn(api, "aiStatus").mockResolvedValue(status);
  render(<QueryClientProvider client={qc}><AgentSettings /></QueryClientProvider>, { wrapper: TooltipProvider }); // as in main.tsx
  return qc;
}

afterEach(() => {
  vi.restoreAllMocks();
  useApp.setState(useApp.getInitialState());
});

it("offers a browser default for a single runtime requiring explicit selection", () => {
  show({
    ...codex, provider: "studio-pay", auth: undefined, available: true, message: "Ready",
    runtime: { label: "Studio Pay", steering: false, replay: "none", pinResolved: false, nativeDefault: false, explicitSelection: true },
  });
  expect(useApp.getState().defaultProvider).toBeNull();
  fireEvent.keyDown(screen.getByRole("button", { name: "Default agent: Choose agent" }), { key: "Enter" });
  fireEvent.click(screen.getByRole("menuitemradio", { name: /Studio Pay/ }));
  expect(useApp.getState().defaultProvider).toBe("studio-pay");
  expect(screen.getByRole("button", { name: "Default agent: Studio Pay" })).toBeTruthy();
});

it("explains Claude onboarding and never requests credentials or generates a terminal command", () => {
  show();
  fireEvent.click(screen.getByText("Set up Claude Code"));
  expect(screen.getByText(/existing personal sign-in/)).toBeTruthy();
  expect(screen.getByText("ANTHROPIC_API_KEY")).toBeTruthy();
  expect(screen.getByText(/billed to the selected account/)).toBeTruthy();
  expect(document.querySelector("input, textarea")).toBeNull();
  expect(document.body.textContent).not.toMatch(/terminal|pnpm |native-agent/);
});

it("starts the installed Claude sign-in only on click and cancels without handling a URL", async () => {
  const action = vi.spyOn(api, "startLogin").mockResolvedValue({ url: null });
  const cancelAction = vi.spyOn(api, "cancelLogin").mockResolvedValue({ cancelled: true });
  const open = vi.spyOn(window, "open").mockImplementation(() => null);
  const signedOut = { ...claude, auth: "signed_out", billing: { source: null } };
  show(signedOut);
  expect(action).not.toHaveBeenCalled();
  vi.mocked(api.aiStatus).mockResolvedValue({ ...signedOut, loginPending: true });
  fireEvent.click(screen.getByRole("button", { name: "Open Claude Code sign-in in your browser" }));
  const cancel = await screen.findByRole("button", { name: "Cancel sign-in" });
  expect(action).toHaveBeenCalledWith("claude-adapter");
  vi.mocked(api.aiStatus).mockResolvedValue(signedOut);
  await waitFor(() => expect(cancel).not.toHaveProperty("disabled", true));
  fireEvent.click(cancel);
  await waitFor(() => expect(cancelAction).toHaveBeenCalledWith("claude-adapter"));
  expect(open).not.toHaveBeenCalled();
  expect(document.querySelector("input, textarea")).toBeNull();
});

it("keeps Codex sign-in explicit, user-opened, cancellable and outside preferences", async () => {
  const url = "https://auth.openai.com/oauth/authorize?state=test";
  const login = vi.spyOn(api, "startLogin").mockResolvedValue({ url });
  const cancel = vi.spyOn(api, "cancelLogin").mockResolvedValue({ cancelled: true });
  const open = vi.spyOn(window, "open").mockImplementation(() => null);
  show();
  expect(login).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Sign in to Codex" }));
  const link = await screen.findByRole("link", { name: /auth.openai.com/ });
  expect(link.getAttribute("href")).toBe(url);
  expect(link.getAttribute("rel")).toContain("noreferrer");
  expect(open).not.toHaveBeenCalled();
  expect(localStorage.getItem("vangogh.app") ?? "").not.toContain(url);
  fireEvent.click(screen.getByRole("button", { name: "Cancel sign-in" }));
  await waitFor(() => expect(screen.queryByRole("link", { name: /auth.openai.com/ })).toBeNull());
  expect(cancel).toHaveBeenCalledTimes(1);
});

it("rejects links outside OpenAI's sign-in origin", async () => {
  vi.spyOn(api, "startLogin").mockResolvedValue({ url: "https://auth.openai.com.example.invalid" });
  show();
  fireEvent.click(screen.getByRole("button", { name: "Sign in to Codex" }));
  expect((await screen.findByRole("alert")).textContent).toMatch(/did not return an OpenAI/);
  expect(screen.queryByRole("link", { name: /auth.openai.com/ })).toBeNull();
});

it("distinguishes Codex usage and reset times from Claude, including unavailable figures", () => {
  const signedIn = { ...codex, available: true, auth: "chatgpt", message: "Ready", usage: { fiveHour: .15 }, usageResets: { fiveHour: 1800000000 } };
  show({ ...registry, runtimes: { codex: signedIn, "claude-adapter": { ...claude, available: true, auth: "api_key", message: "Ready" } } });
  expect(screen.getByRole("group", { name: "Codex usage" }).textContent).toMatch(/15%Resets/);
  expect(screen.getByRole("group", { name: "Claude Code usage" }).textContent).toMatch(/No usage limits reported/);
  expect(screen.getAllByRole("meter")).toHaveLength(1);
  expect(screen.queryByRole("button", { name: /Sign in/ })).toBeNull();
});

it("lets a reloaded tab cancel a pending native login without recovering its private URL", async () => {
  const cancel = vi.spyOn(api, "cancelLogin").mockResolvedValue({ cancelled: true });
  const login = vi.spyOn(api, "startLogin");
  show({ ...codex, loginPending: true });
  vi.mocked(api.aiStatus).mockResolvedValue(codex);
  expect(screen.getByText(/original tab/)).toBeTruthy();
  expect(screen.queryByRole("link", { name: /auth.openai.com/ })).toBeNull();
  expect(screen.queryByRole("button", { name: "Sign in to Codex" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Cancel sign-in" }));
  await screen.findByRole("button", { name: "Sign in to Codex" });
  expect(cancel).toHaveBeenCalledTimes(1);
  expect(login).not.toHaveBeenCalled();
});

it("keeps the link while waiting and removes it after an observed native login failure", async () => {
  const url = "https://auth.openai.com/oauth/authorize?state=test";
  vi.spyOn(api, "startLogin").mockResolvedValue({ url });
  const qc = show(codex);
  vi.mocked(api.aiStatus).mockResolvedValue({ ...codex, loginPending: true });
  fireEvent.click(screen.getByRole("button", { name: "Sign in to Codex" }));
  await screen.findByRole("link", { name: /auth.openai.com/ });
  await waitFor(() => expect(qc.getQueryData(keys.aiStatus)).toMatchObject({ loginPending: true }));
  expect(screen.getByRole("link", { name: /auth.openai.com/ }).getAttribute("href")).toBe(url);
  qc.setQueryData(keys.aiStatus, { ...codex, loginError: "Expired authorization" });
  expect((await screen.findByRole("alert")).textContent).toContain("Expired authorization");
  await waitFor(() => expect(screen.queryByRole("link", { name: /auth.openai.com/ })).toBeNull());
});

it("requires consent and clears temporary keys on validation, failure, success and closing", async () => {
  const connect = vi.spyOn(api, "configureBilling").mockResolvedValue(undefined);
  const qc = show({ ...claude, billing: { source: null } });
  const summary = screen.getByText("Connect a metered account");
  fireEvent.click(summary);
  fireEvent.keyDown(screen.getByRole("button", { name: /^Billing source/ }), { key: "Enter" });
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Temporary Console key" }));
  const input = screen.getByLabelText("Temporary Anthropic Console API key") as HTMLInputElement;
  expect(input.type).toBe("password");
  expect(input.autocomplete).toBe("off");
  const allow = screen.getByRole("button", { name: "Allow metered requests" });
  fireEvent.change(input, { target: { value: "sk-ant-oat01-subscription-example" } });
  fireEvent.click(allow);
  expect(screen.getByRole("alert").textContent).toMatch(/Subscription credentials/);
  expect(input.value).toBe("");
  expect(connect).not.toHaveBeenCalled();

  const key = "sk-ant-api03-test-only-123456789";
  fireEvent.change(input, { target: { value: key } });
  fireEvent.click(summary);
  await waitFor(() => expect(input.value).toBe(""));
  expect(connect).not.toHaveBeenCalled();
  fireEvent.click(summary);
  connect.mockRejectedValueOnce(new Error("Agent busy"));
  fireEvent.change(input, { target: { value: key } });
  fireEvent.click(allow);
  expect(input.value).toBe("");
  expect((await screen.findByRole("alert")).textContent).toBe("Agent busy");
  fireEvent.change(input, { target: { value: key } });
  fireEvent.click(allow);
  expect(input.value).toBe("");
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(connect).toHaveBeenCalledTimes(2);
  expect(connect).toHaveBeenLastCalledWith("claude-adapter", { source: "anthropic", allowMetered: true, consoleKey: key });
  const persisted = JSON.stringify([localStorage, sessionStorage, qc.getQueriesData({}),
    qc.getMutationCache().getAll().map(m => m.state.variables), useApp.getState()]);
  expect(persisted).not.toContain(key);
});

it("authorizes only the account reported by Codex and allows disconnection without a key", async () => {
  const change = vi.spyOn(api, "configureBilling").mockResolvedValue(undefined);
  const ready = { ...codex, auth: "apiKey", billing: { source: null } };
  show(ready);
  vi.mocked(api.aiStatus).mockResolvedValue({ ...ready, available: true, billing: { source: "apiKey" } });
  expect(change).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Connect a metered account"));
  expect(document.querySelector("input")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Allow metered requests" }));
  expect(change).toHaveBeenLastCalledWith("codex", { allowMetered: true, source: "apiKey" });
  const disconnect = await screen.findByRole("button", { name: "Disconnect metered account" });
  vi.mocked(api.aiStatus).mockResolvedValue(ready);
  fireEvent.click(disconnect);
  await screen.findByText("Connect a metered account");
  expect(change).toHaveBeenLastCalledWith("codex", { allowMetered: false, source: null });
});

it("bypasses cached diagnostics only for the agent the user asks to check", async () => {
  show();
  const check = vi.mocked(api.aiStatus);
  await waitFor(() => expect(screen.getAllByRole("button", { name: "Check again" })).toHaveLength(2));
  fireEvent.click(screen.getAllByRole("button", { name: "Check again" })[0]!);
  await waitFor(() => expect(check).toHaveBeenCalledWith("codex"));
  await waitFor(() => {
    const button = screen.getAllByRole("button", { name: "Check again" })[1] as HTMLButtonElement;
    expect(button.disabled).toBe(false);
  });
  fireEvent.click(screen.getAllByRole("button", { name: "Check again" })[1]!);
  await waitFor(() => expect(check).toHaveBeenCalledWith("claude-adapter"));
});
