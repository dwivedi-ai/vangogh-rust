import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { TooltipProvider } from "@vangogh/ui";
import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { api, type AiStatus, type SessionInfo } from "../../api";
import { queryClient } from "../../api/client";
import { RuntimeTrigger } from "../../editor/ai/RuntimeTrigger";
import { routeForSend } from "../../editor/ai/route";
import { useEditor } from "../../editor/store";
import { keys } from "../../api/queries";
import { metered, providerKey, runtimeChoice, useApp } from "../../state/app";
import { RuntimeHistory, RuntimePicker } from "../ModelSelect";

const codex: AiStatus = {
  available: true, provider: "codex", defaultModel: "codex-default", modelChoices: { studio: "Studio" },
  resolvedDefaultModel: "studio", modelImages: { studio: true }, modelEfforts: { studio: ["low", "high"] },
  usageWarning: null, paused: false, usage: {}, message: "Ready",
};
const claude: AiStatus = { ...codex, provider: "claude-adapter", defaultModel: "sonnet", modelChoices: { opus: "Opus" }, resolvedDefaultModel: "sonnet", modelImages: { opus: false }, modelEfforts: { opus: ["medium"] } };
const both: AiStatus = { ...codex, runtimes: { codex, "claude-adapter": claude } };
const studioPay: AiStatus = {
  ...codex, provider: "studio-pay",
  runtime: { label: "Studio Pay", steering: false, replay: "none", pinResolved: false, nativeDefault: false, explicitSelection: true },
};

it("labels a ready runtime metered only when its adapter reports a billed account", () => {
  for (const status of [claude, { ...claude, plan: "personal" as const }, { ...codex, plan: "metered" as const, available: false }]) {
    expect(metered(status)).toBe(false);
  }
  for (const status of [{ ...claude, plan: "metered" as const }, { ...codex, plan: "metered" as const }]) {
    expect(metered(status)).toBe(true);
  }
});

function renderSelectors(status: AiStatus) {
  const client = new QueryClient();
  client.setQueryData(keys.aiStatus, status);
  render(
    <QueryClientProvider client={client}>
      <RuntimePicker sessionKey="S" />
    </QueryClientProvider>,
    { wrapper: TooltipProvider }, // as in the app (main.tsx): option labels carry overflow tooltips
  );
}

function open(name: RegExp) {
  fireEvent.keyDown(screen.getByRole("button", { name }), { key: "Enter" });
}

function choose(name: RegExp, option: RegExp) {
  open(name);
  fireEvent.click(screen.getByRole("menuitemradio", { name: option }));
}

afterEach(() => {
  vi.restoreAllMocks();
  queryClient.clear();
  useEditor.setState(useEditor.getInitialState());
  useApp.setState(useApp.getInitialState());
});

it("switches services from the keyboard and keeps each model choice", () => {
  renderSelectors(both);
  choose(/^Model/, /Studio/);
  choose(/^Agent/, /Claude Code/);
  expect(screen.getByRole("button", { name: "Model: Server default" })).toBeTruthy();
  choose(/^Model/, /Opus/);
  expect(runtimeChoice(useApp.getState(), both, "S")).toMatchObject({ provider: "claude-adapter", model: "opus" });
  choose(/^Agent/, /Codex/);
  expect(screen.getByRole("button", { name: "Model: Studio" })).toBeTruthy();
  expect(runtimeChoice(useApp.getState(), both, "S")).toMatchObject({ provider: "codex", model: "studio" });
});

it("keeps the chosen agent when sign-in fails and offers the other agent explicitly", () => {
  const status = { ...both, runtimes: { codex: { ...codex, available: false, message: "Sign in" }, "claude-adapter": claude } };
  renderSelectors(status);
  expect(screen.queryByRole("button", { name: /^Model/ })).toBeNull();
  open(/^Agent.*Codex/);
  expect(screen.getByText("Sign in")).toBeTruthy();
  expect(screen.getByRole("menuitemradio", { name: /Codex/ }).getAttribute("aria-disabled")).toBe("true");
  expect(runtimeChoice(useApp.getState(), status, "S").provider).toBe("codex");
  fireEvent.click(screen.getByRole("menuitemradio", { name: /Claude Code/ }));
  expect(runtimeChoice(useApp.getState(), status, "S").provider).toBe("claude-adapter");
});

it("pins the sent request, transferring a newer preference to the assigned session", () => {
  const app = useApp.getState();
  const key = providerKey(null, "file");
  const sent = runtimeChoice(app, both, key);
  app.setProvider("claude-adapter", key);
  app.pinProvider(sent.provider!, key, "S");
  app.setProvider("codex");
  expect(sent.provider).toBe("codex");
  expect(runtimeChoice(useApp.getState(), both, "S").provider).toBe("claude-adapter");
  expect(runtimeChoice(useApp.getState(), both, key).provider).toBe("codex");
  const restarted = runtimeChoice(useApp.getState(), codex, "S");
  expect(restarted.provider).toBe("claude-adapter");
  expect(restarted.runtime).toBeUndefined();
  expect(runtimeChoice(useApp.getState(), codex, key).provider).toBe("codex");
  expect(runtimeChoice(useApp.getState(), { ...codex, provider: null, available: false }, key).provider).toBeUndefined();
});

it("isolates model, effort and image support per session and provider", () => {
  renderSelectors(both);
  choose(/^Model/, /Studio/);
  choose(/^Reasoning effort/, /High/);
  const choice = (key: string) => runtimeChoice(useApp.getState(), both, key);
  expect(choice("S").request).toEqual({ provider: "codex", model: "studio", effort: "high" });
  expect(choice("other").request).toEqual({ provider: "codex" });
  choose(/^Agent/, /Claude Code/);
  expect(screen.queryByRole("button", { name: /^Reasoning/ })).toBeNull();
  choose(/^Model/, /Opus/);
  choose(/^Reasoning effort/, /Medium/);
  expect(choice("S")).toMatchObject({ provider: "claude-adapter", model: "opus", effort: "medium", images: false });
  choose(/^Agent/, /Codex/);
  expect(choice("S")).toMatchObject({ provider: "codex", model: "studio", effort: "high", images: true });
  choose(/^Reasoning effort/, /Auto/);
  expect(choice("S").request).toEqual({ provider: "codex", model: "studio" });
});

it("restores portable session history and keeps stale choices visible until corrected", () => {
  const app = useApp.getState();
  const history = { id: "S", lastProvider: "claude-adapter", lastModel: "opus", lastEffort: "medium" };
  expect(runtimeChoice(app, both, "S", history).request).toEqual({ provider: "claude-adapter", model: "opus", effort: "medium" });
  expect(runtimeChoice(app, both, "other", history).request).toEqual({ provider: "codex" });
  expect(runtimeChoice(app, both, "S", { ...history, lastModel: "removed" }).issue).toMatch(/removed is unavailable/);
  expect(runtimeChoice(app, both, "S", { ...history, lastEffort: "unsupported" }).issue).toMatch(/unsupported reasoning/);
});

it("never infers billing consent from a different provider's sign-in failure", () => {
  const status = { ...claude, runtimes: { codex: { ...codex, available: false, auth: "signed_out", message: "Sign in" }, "claude-adapter": claude } };
  expect(runtimeChoice(useApp.getState(), status, "S")).toMatchObject({ provider: "codex", issue: "Sign in" });
  const onlyPaid = { ...claude, runtimes: { "claude-adapter": claude } };
  expect(runtimeChoice(useApp.getState(), onlyPaid, "S").issue).toMatch(/Choose an agent/);
  useApp.getState().setProvider("claude-adapter", "S");
  expect(runtimeChoice(useApp.getState(), onlyPaid, "S").issue).toBeNull();
});

it("requires a third runtime's explicit selection even when it is the only one installed", async () => {
  const key = providerKey(null, "F");
  for (const status of [studioPay, { ...studioPay, runtimes: {} }, { ...studioPay, runtimes: { "studio-pay": studioPay } }]) {
    const initial = runtimeChoice(useApp.getState(), status, key);
    expect(initial.issue).toBe("Choose an agent.");
    expect(initial.request).toEqual({});
    expect(initial.configured?.["studio-pay"]?.provider).toBe("studio-pay");
  }
  queryClient.setQueryData(keys.aiStatus, studioPay);
  await expect(routeForSend("F", null)).rejects.toThrow("Choose an agent.");
  render(<QueryClientProvider client={queryClient}><RuntimeTrigger sessionKey={key} /></QueryClientProvider>);
  fireEvent.click(screen.getByRole("button", { name: "Next request · Choose agent" }));
  fireEvent.click(screen.getByRole("button", { name: /Studio Pay/ }));
  expect((await routeForSend("F", null)).request).toEqual({ provider: "studio-pay" });
  expect(runtimeChoice(useApp.getState(), studioPay, "other").issue).toBe("Choose an agent.");
  expect(runtimeChoice(useApp.getState(), codex, key).issue).toMatch(/studio-pay unavailable/);
});

it("keeps the operator-selected direct API, ordinary singleton and offline routes intact", () => {
  const app = useApp.getState();
  const direct = { ...studioPay, provider: "anthropic", runtime: { ...studioPay.runtime!, label: "Anthropic API" } };
  expect(runtimeChoice(app, direct)).toMatchObject({ provider: "anthropic", issue: null });
  expect(runtimeChoice(app, { ...direct, runtimes: { anthropic: direct } }).issue).toBe("Choose an agent.");
  const local = { ...studioPay, runtime: { ...studioPay.runtime!, explicitSelection: false } };
  expect(runtimeChoice(app, local)).toMatchObject({ provider: "studio-pay", issue: null });
  const demo = runtimeChoice(app, { ...codex, provider: "demo" });
  expect(demo.request).toEqual({});
  expect(demo.configured).toBeUndefined();
  expect(demo.issue).toBeNull();
});

it("honors explicit selection on a preferred fallback runtime", () => {
  const explicit = { ...codex, runtime: { ...studioPay.runtime!, label: "Codex" } };
  const status = { ...studioPay, runtimes: { "studio-pay": studioPay, codex: explicit } };
  expect(runtimeChoice(useApp.getState(), status).issue).toBe("Choose an agent.");
});

it("does not infer consent from a metered legacy singleton without a descriptor", () => {
  const legacy = { ...claude, auth: "api_key_helper", plan: "metered" as const };
  expect(runtimeChoice(useApp.getState(), legacy).issue).toBe("Choose an agent.");
  expect(runtimeChoice({ ...useApp.getState(), defaultProvider: "claude-adapter" }, legacy).issue).toBeNull();
});

it("transfers an in-flight model change without rewriting the sent request", () => {
  const draft = providerKey(null, "file");
  const app = useApp.getState();
  app.setModel("codex", { model: "studio", effort: "high" }, draft);
  const sent = runtimeChoice(useApp.getState(), both, draft);
  app.setModel("codex", { model: "studio", effort: "low" }, draft);
  app.pinProvider("codex", draft, "S", sent);
  expect(sent.request.effort).toBe("high");
  expect(runtimeChoice(useApp.getState(), both, "S").request.effort).toBe("low");
  expect(runtimeChoice(useApp.getState(), both, draft).request).toEqual({ provider: "codex" });
});

it("distinguishes the runtime's native default from omitting the model", () => {
  const status: AiStatus = {
    ...claude, resolvedDefaultModel: "sonnet-01",
    modelChoices: { default: "Account default", sonnet: "Sonnet" },
    modelEfforts: { default: ["low"], sonnet: ["medium"] }, modelResolutions: { default: "native-02" },
  };
  renderSelectors(status);
  const initial = useApp.getState();
  const current = () => runtimeChoice(useApp.getState(), status, "S");
  expect(current().efforts).toEqual(["medium"]);
  choose(/^Model/, /Account default/);
  expect(current().efforts).toEqual(["low"]);
  choose(/^Reasoning effort/, /Low/);
  const sent = { provider: "claude-adapter", model: "default", effort: "low" };
  expect(current().request).toEqual(sent);
  const history = { id: "S", lastProvider: sent.provider, lastModel: sent.model, lastEffort: "low" };
  expect(runtimeChoice(initial, status, "S", history).request).toEqual(sent);
  choose(/^Model/, /Server default/);
  expect(current().request).toEqual({ provider: "claude-adapter" });
});

it("uses the native project model to check implicit Codex inputs, even when the picker suggests a different default", () => {
  const status: AiStatus = {
    ...codex, resolvedDefaultModel: undefined, catalogDefaultModel: "basic",
    modelChoices: { basic: "Basic", studio: "Studio" },
    modelEfforts: { basic: ["low"], studio: ["low", "high"] }, modelImages: { basic: false, studio: true },
  };
  const app = useApp.getState();
  const choose = (model: string) => {
    app.setModel("codex", { model, effort: "high" }, "S");
    return runtimeChoice(useApp.getState(), status, "S");
  };
  const implicit = choose("default");
  expect(implicit.images).toBeUndefined();
  expect(implicit.efforts).toEqual(["low", "high"]);
  expect(implicit.issue).toBeNull();
  expect(implicit.request).toEqual({ provider: "codex", effort: "high" });
  const explicit = choose("basic");
  expect(explicit.images).toBe(false);
  expect(explicit.issue).toMatch(/high reasoning/);
});

it("does not show a default destination while portable conversation settings load", () => {
  const client = new QueryClient();
  client.setQueryData(keys.aiStatus, both);
  const content = (sessions: SessionInfo[]) => (
    <QueryClientProvider client={client}>
      <RuntimeHistory value={sessions}><RuntimePicker sessionKey="S" /></RuntimeHistory>
    </QueryClientProvider>
  );
  const view = render(content([]));
  expect(screen.getByRole("button", { name: /^Agent for next request: Choose agent/ })).toBeTruthy();
  view.rerender(content([{ id: "S", lastProvider: "claude-adapter" } as SessionInfo]));
  expect(screen.getByRole("button", { name: /^Agent for next request: Claude Code/ })).toBeTruthy();
});

it("requires an explicit switch before replacing a native pin with a direct provider", () => {
  const direct = { ...claude, provider: "anthropic" };
  useApp.getState().setProvider("codex", "S");
  const before = runtimeChoice(useApp.getState(), direct, "S");
  expect(before.issue).toMatch(/Codex unavailable/);
  expect(before.request.provider).toBe("codex");
  expect(before.configured?.anthropic).toBe(direct);
  useApp.getState().setProvider("anthropic", "S");
  expect(runtimeChoice(useApp.getState(), direct, "S")).toMatchObject({ issue: null, request: { provider: "anthropic" } });
});

it("resolves a deep link from its loaded page and refuses a different displayed route", async () => {
  useEditor.setState({ fileId: "F", projectId: "P" });
  queryClient.setQueryData(keys.aiStatus, both);
  queryClient.setQueryData(keys.session("P", "S"), {
    pages: [{ id: "S", lastProvider: "claude-adapter", lastModel: "opus" }],
  });
  const get = vi.spyOn(api, "getSession");
  await expect(routeForSend("F", "S", { provider: "codex" })).rejects.toThrow("agent settings changed");
  await expect(routeForSend("F", "S", { provider: "claude-adapter", model: "opus" }))
    .resolves.toMatchObject({ request: { provider: "claude-adapter", model: "opus" } });
  expect(get).not.toHaveBeenCalled();
});

it.each([true, false, undefined])("shows the signed-in CLI credit warning before sending when enabled (%s)", (extraUsageEnabled) => {
  const client = new QueryClient();
  client.setQueryData(keys.aiStatus, { ...both, runtimes: { "claude-adapter": { ...claude, extraUsageEnabled } } });
  useApp.setState({ defaultProvider: "claude-adapter" });
  render(<QueryClientProvider client={client}><RuntimeTrigger sessionKey={providerKey(null, "F")} /></QueryClientProvider>);
  // The paid route stays in the trigger itself, next to Send.
  const trigger = screen.getByRole("button", { name: /^Next request ·/ });
  expect(trigger.textContent?.includes("Credits on")).toBe(!!extraUsageEnabled);
  expect(trigger.textContent).not.toContain("Metered");
});

it("honors a personal Claude primary on a fresh request without overriding a session or inferring billing consent", async () => {
  const app = useApp.getState();
  const primary = (agent: AiStatus) => ({ ...agent, runtimes: { "claude-adapter": agent, codex } });
  const personal = { ...claude, auth: "subscription", plan: "personal" as const, billing: { source: null } };
  const status = primary(personal);
  const key = providerKey(null, "F");
  queryClient.setQueryData(keys.aiStatus, status);
  const choice = runtimeChoice(app, status, key);
  expect(choice).toMatchObject({ provider: "claude-adapter", issue: null });
  expect((await routeForSend("F", null, choice.request)).request).toEqual({ provider: "claude-adapter" });
  expect(runtimeChoice({ ...app, defaultProvider: "codex" }, status, key).provider).toBe("codex");
  expect(runtimeChoice(app, status, "S", { id: "S", lastProvider: "codex", lastModel: "studio" }).provider).toBe("codex");
  for (const agent of [claude, { ...claude, auth: "api_key_helper", plan: "metered" as const }, { ...personal, available: false },
    { ...personal, plan: "metered" as const, billing: { source: "anthropic" } }]) {
    expect(runtimeChoice(app, primary(agent), key).provider).toBe("codex");
  }
});

it("selects an unbundled third runtime and preserves the pin after removal", () => {
  const studio: AiStatus = {
    ...codex, provider: "studio-local", defaultModel: "design", resolvedDefaultModel: "design",
    modelChoices: { precise: "Precise" }, modelEfforts: { precise: ["deep"] },
    runtime: { label: "Studio Local", steering: true, replay: "none", pinResolved: false, nativeDefault: false, explicitSelection: false },
  };
  const installed = { ...both, runtimes: { ...both.runtimes, "studio-local": studio } };
  const prefs = { ...useApp.getState(), sessionProviders: { S: "studio-local" },
    sessionModels: { S: { "studio-local": { model: "precise", effort: "deep" } } } };
  const selected = runtimeChoice(prefs, installed, "S");
  expect(selected.issue).toBeNull();
  expect(selected.request).toEqual({ provider: "studio-local", model: "precise", effort: "deep" });
  expect(runtimeChoice(prefs, both, "S").issue).toMatch(/unavailable/);
});
