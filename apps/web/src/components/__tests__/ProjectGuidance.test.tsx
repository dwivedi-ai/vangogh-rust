import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { api, type ProjectDecision } from "../../api";
import { keys } from "../../api/queries";
import { ProjectGuidance } from "../ProjectGuidance";

const initial: ProjectDecision = {
  id: "D", text: "Keep totals visible", createdAt: "2026-12-12T10:00:00Z",
  source: "https://example.invalid/<img src=x>", scope: "Checkout", reason: "Clarity", retired: false, supersedes: null,
};

async function mount() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  vi.spyOn(api, "projectGuidance").mockResolvedValue({ brief: "Payments", decisions: [initial] });
  const save = vi.spyOn(api, "changeGuidance");
  render(<QueryClientProvider client={client}><ProjectGuidance projectId="P" /></QueryClientProvider>);
  await screen.findByText("Payments");
  return { client, save };
}

const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const type = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
afterEach(() => vi.restoreAllMocks());

it("sends the revision captured when editing and renders only local evidence links", async () => {
  const { client, save } = await mount();
  const id = "01K00000000000000000000000";
  const hash = "a".repeat(64);
  const decision = { ...initial, source: `asset:${id}@${hash}`, scope: `File ${id} · Layers 1:2` };
  const current = { brief: "Current", decisions: [decision], revision: "old" };
  act(() => client.setQueryData(keys.guidance("P"), current));
  expect((await screen.findByRole("link", { name: /View asset/ })).getAttribute("href")).toContain("?asset=asset%3A");
  expect(screen.getByRole("link", { name: "Layer 1:2" }).getAttribute("href")).toBe(`/files/${id}?node=1%3A2`);
  save.mockResolvedValue(current);
  click("Edit brief");
  type("Project brief", "Latest");
  click("Save brief");
  await waitFor(() => expect(save).toHaveBeenCalledWith("P", { kind: "brief", brief: "Latest", revision: "old" }));
});

it("saves a brief in its project and preserves input after a write fails", async () => {
  const { save } = await mount();
  save.mockRejectedValueOnce(new Error("Read-only")).mockResolvedValueOnce({ brief: "Accessibility", decisions: [initial] });
  click("Edit brief");
  type("Project brief", "Accessibility");
  click("Save brief");
  await screen.findByText("Read-only");
  expect(screen.getByDisplayValue("Accessibility")).toBeTruthy();
  click("Save brief");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(save).toHaveBeenCalledWith("P", { kind: "brief", brief: "Accessibility" });
  expect(screen.getByText("Accessibility")).toBeTruthy();
});

it("links local source threads and scopes while keeping arbitrary evidence inert", async () => {
  const { client } = await mount();
  const id = "01K00000000000000000000000";
  const evidence = { ...initial, source: `Thread ${id} · File ${id} · https://external.invalid/foo` };
  const scope = { ...initial, id: "S", source: null, scope: `File ${id} · Layers 2:3, 2:3 · At 12:45 PM` };
  act(() => client.setQueryData(keys.guidance("P"), { brief: "Current", decisions: [evidence, scope] }));
  expect((await screen.findByRole("link", { name: /Thread / })).getAttribute("href")).toBe(`/files/${id}?session=${id}`);
  expect(screen.getByRole("link", { name: /File / }).getAttribute("href")).toBe(`/files/${id}`);
  expect(screen.getByRole("link", { name: "Layer 2:3" }).getAttribute("href")).toBe(`/files/${id}?node=2%3A3`);
  expect(screen.getAllByRole("link")).toHaveLength(3);
});

it("saves an explicit decision with scope, reason and evidence and keeps sources inert", async () => {
  const fetch = vi.spyOn(globalThis, "fetch");
  const { save } = await mount();
  expect(screen.getByText(/Evidence ·/).querySelector("img, a")).toBeNull();
  save.mockResolvedValue({ brief: "Payments", decisions: [initial] });
  click("Remember a decision");
  type("Decision", "Use tokens");
  type("Reason (optional)", "Theme switching");
  type("Scope (optional)", "Header");
  type("Evidence (optional)", "Note 3");
  expect(save).not.toHaveBeenCalled();
  click("Save decision");
  await waitFor(() => expect(save).toHaveBeenCalledExactlyOnceWith("P", {
    kind: "remember", decision: { text: "Use tokens", scope: "Header", reason: "Theme switching", source: "Note 3" },
  }));
  expect(fetch).not.toHaveBeenCalled();
});

it("preserves superseded decisions as history and confirms forgetting", async () => {
  const { save } = await mount();
  const next = { ...initial, id: "D2", text: "Show the full breakdown", supersedes: initial.id };
  save.mockResolvedValue({ brief: "Payments", decisions: [{ ...initial, retired: true }, next] });
  click("Supersede");
  type("Decision", next.text);
  click("Save decision");
  await screen.findByText("Previous decisions (1)");
  expect(save).toHaveBeenCalledWith("P", expect.objectContaining({ kind: "remember", supersedes: "D" }));
  fireEvent.click(within(screen.getByText(next.text).closest("article")!).getByText("Forget"));
  expect(save).toHaveBeenCalledTimes(1);
  fireEvent.click(within(screen.getByRole("dialog")).getByText("Forget"));
  await waitFor(() => expect(save).toHaveBeenLastCalledWith("P", { kind: "forget", id: "D2" }));
});

it("does not overwrite a decision refreshed while its edit dialog is open", async () => {
  const { client, save } = await mount();
  click("Edit");
  type("Decision", "My local wording");
  act(() => client.setQueryData(keys.guidance("P"), { brief: "Payments", decisions: [{ ...initial, text: "Changed elsewhere" }] }));
  await screen.findByText(/changed elsewhere\. Copy/);
  click("Save decision");
  expect(save).not.toHaveBeenCalled();
  expect(screen.getByDisplayValue("My local wording")).toBeTruthy();
});

it("can clear optional evidence and cancel a pending forget without another write", async () => {
  const { save } = await mount();
  save.mockResolvedValue({ brief: "Payments", decisions: [{ ...initial, text: "Updated", source: null }] });
  click("Edit");
  type("Decision", " Updated ");
  type("Evidence (optional)", "");
  click("Save decision");
  await screen.findByText("Updated");
  expect(save).toHaveBeenCalledExactlyOnceWith("P", {
    kind: "edit", id: "D", decision: { text: "Updated", scope: "Checkout", reason: "Clarity", source: "" },
  });
  expect(screen.queryByText(/Evidence ·/)).toBeNull();
  click("Forget");
  click("Cancel");
  expect(save).toHaveBeenCalledTimes(1);
  expect(screen.getByText("Updated")).toBeTruthy();
});

it("keeps a locally drafted brief when another edit appears", async () => {
  const { client, save } = await mount();
  click("Edit brief");
  type("Project brief", "Draft for checkout");
  act(() => client.setQueryData(keys.guidance("P"), { brief: "Changed elsewhere", decisions: [initial] }));
  await screen.findByText(/changed elsewhere\. Copy/);
  click("Save brief");
  expect(save).not.toHaveBeenCalled();
  expect(screen.getByDisplayValue("Draft for checkout")).toBeTruthy();
});

it("links past the compact selection label without making a long list on open", async () => {
  const { client } = await mount();
  const id = "01K00000000000000000000000";
  const layers = Array.from({ length: 21 }, (_, i) => "2:" + (i + 1));
  const scope = `File ${id} · Layers ${layers.slice(0, 10).join(", ")} and 11 more`;
  act(() => client.setQueryData(keys.guidance("P"), { brief: "Payments", decisions: [{ ...initial, scope, layers }] }));
  await screen.findByRole("button", { name: "More layers" });
  expect(screen.queryByText("Layer 2:11")).toBeNull();
  click("More layers");
  expect(screen.getByRole("link", { name: "Layer 2:11" }).getAttribute("href")).toContain("node=2%3A11");
  click("More layers");
  expect(screen.getByRole("link", { name: "Layer 2:21" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "More layers" })).toBeNull();
});
