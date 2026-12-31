import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render as mountUi, screen, waitFor } from "@testing-library/react";
import { TooltipProvider } from "@vangogh/ui";
import type { ReactElement } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { api, type ProjectAsset } from "../../api";
import * as picker from "../../lib/files";
import { ProjectAssets } from "../ProjectAssets";

/** The app shell provides tooltips; icon buttons and the Find layers explanation need it. */
const render = (ui: ReactElement) => mountUi(ui, { wrapper: TooltipProvider });

const current = "a".repeat(64);
const previous = "b".repeat(64);
const asset: ProjectAsset = {
  id: "A", path: "icons/Mark.png", hash: current, mime: "image/png", bytes: 200, width: 10, height: 20,
  missing: false, revisions: [previous, current], origin: "filesystem", retrievedAt: "2026-12-12T10:00:00Z",
  attribution: "<img src=x>", license: "unknown",
};
const image = new File(["fixture"], "mark.png", { type: "image/png" });
const expected = { origin: asset.origin, attribution: asset.attribution, license: asset.license };

function mount(assets: ProjectAsset[] = [asset], skipped = 0) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const list = vi.spyOn(api, "projectAssets").mockResolvedValue({ assets, skipped });
  const upload = vi.spyOn(api, "importAsset").mockResolvedValue(asset);
  const restore = vi.spyOn(api, "restoreAsset").mockResolvedValue();
  const view = render(<QueryClientProvider client={client}><ProjectAssets projectId="P" fileId="F" /></QueryClientProvider>);
  return { ...view, list, upload, restore };
}

const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
/** Rows open on a click of the whole row (Q-04): the name, format and size are its label. */
const expand = async (path = asset.path) => fireEvent.click(await screen.findByRole("button", { name: new RegExp(path.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")), expanded: false }));
const revision = () => screen.getByRole("button", { name: /^Preview revision:/ });
const openRevisions = () => fireEvent.keyDown(revision(), { key: "Enter" });
const choose = (hash: string) => {
  openRevisions();
  fireEvent.click(screen.getByRole("menuitemradio", { name: new RegExp("^" + hash.slice(0, 12)) }));
};
const drop = (...files: File[]) => fireEvent.drop(screen.getByRole("region", { name: "Project assets" }), { dataTransfer: { files } });
afterEach(() => vi.restoreAllMocks());

it("shows recorded revisions until the asset index can refresh and keeps previews available", async () => {
  const list = vi.spyOn(api, "projectAssets").mockResolvedValue({ assets: [asset], skipped: 0, recordedOnly: true });
  const upload = vi.spyOn(api, "importAsset");
  render(<QueryClientProvider client={new QueryClient()}><ProjectAssets projectId="P" /></QueryClientProvider>);
  await screen.findByText(/Showing the last recorded revisions/);
  await expand();
  expect(revision().getAttribute("aria-label")).toBe(`Preview revision: ${current.slice(0, 12)} · Current`);
  expect(screen.getByRole("button", { name: "Edit details" }).hasAttribute("disabled")).toBe(true);
  expect(screen.queryByText("Import image")).toBeNull();
  drop(image);
  expect(upload).not.toHaveBeenCalled();
  list.mockResolvedValue({ assets: [asset], skipped: 0 });
  fireEvent.click(screen.getByRole("button", { name: /^Refresh/ }));
  await screen.findByText("Import image");
  expect(screen.queryByText(/Showing the last recorded revisions/)).toBeNull();
});

it("can review a pinned revision before a project has any design files", async () => {
  const id = "01K00000000000000000000000";
  const client = new QueryClient();
  vi.spyOn(api, "projectAssets").mockResolvedValue({ assets: [{ ...asset, id }], skipped: 0 });
  const { container } = render(<QueryClientProvider client={client}>
    <ProjectAssets projectId="P" initialFilter={`asset:${id}@${previous}`} />
  </QueryClientProvider>);
  await screen.findByText(asset.path);
  expect(container.querySelector("img")?.getAttribute("src")).toBe(`/api/projects/P/assets/${id}/preview?hash=${previous}`);
  expect(screen.queryByText("Replace original…")).toBeNull();
  expect(revision().getAttribute("aria-label")).toBe(`Preview revision: ${previous.slice(0, 12)}`);
});

it("requires a local preview and confirmation before replacing immutable project originals", async () => {
  const save = vi.spyOn(api, "setOriginal").mockResolvedValue({ ...asset, hash: previous });
  const revoke = vi.fn();
  class PreviewUrl extends URL {
    static override createObjectURL() { return "blob:local-preview"; }
    static override revokeObjectURL = revoke;
  }
  vi.stubGlobal("URL", PreviewUrl);
  try {
    mount();
    await expand();
    click("Replace original…");
    fireEvent.change(screen.getByLabelText("Replacement image"), { target: { files: [image] } });
    const preview = await screen.findByAltText("Replacement preview");
    click("Replace original");
    expect(save).not.toHaveBeenCalled();
    fireEvent.load(preview);
    click("Replace original");
    await waitFor(() => expect(save).toHaveBeenCalledExactlyOnceWith("P", asset.id, current, "replace", image));
    await waitFor(() => expect(revoke).toHaveBeenCalledWith("blob:local-preview"));
  } finally {
    vi.unstubAllGlobals();
  }
});

it("leaves the dialog open on an incorrect located file and never edits read-only projects", async () => {
  const save = vi.spyOn(api, "setOriginal").mockRejectedValue(new Error("Expected the original copy"));
  const { unmount, upload } = mount([{ ...asset, missing: true }]);
  await screen.findByText(asset.path);
  click("Locate original…");
  fireEvent.change(screen.getByLabelText("Original file"), { target: { files: [image] } });
  click("Restore copy");
  await screen.findByText("Expected the original copy");
  expect(save).toHaveBeenCalledExactlyOnceWith("P", asset.id, current, "locate", image);
  click("Cancel");
  unmount();
  render(<QueryClientProvider client={new QueryClient()}><ProjectAssets projectId="P" readOnly /></QueryClientProvider>);
  await screen.findByText(asset.path);
  drop(image);
  expect(upload).not.toHaveBeenCalled();
  expect(screen.queryByText("Import image")).toBeNull();
  expect(screen.getByRole("button", { name: "Locate original…" }).hasAttribute("disabled")).toBe(true);
});

it("searches project paths, keeps attribution inert and only previews project blob hashes", async () => {
  const { container, restore } = mount([{ ...asset, revisions: [previous, "https://example.invalid/", current] },
    { ...asset, id: "B", path: "Bad.svg", hash: "not-a-hash", mime: "image/svg+xml" }], 2);
  await screen.findByText("icons/Mark.png");
  expect(screen.getByRole("status").textContent).toContain("Skipped 2");
  expect(container.querySelectorAll("img")).toHaveLength(1);
  const src = () => container.querySelector("img")?.getAttribute("src");
  expect(src()).toBe("/api/files/F/blobs/" + current);
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: " MARK " } });
  expect(screen.queryByText("Bad.svg")).toBeNull();
  await expand("icons/Mark.png");
  openRevisions();
  expect(screen.getAllByRole("menuitemradio")).toHaveLength(2);
  fireEvent.click(screen.getByRole("menuitemradio", { name: new RegExp("^" + previous.slice(0, 12)) }));
  expect(src()).toBe("/api/files/F/blobs/" + previous);
  expect(restore).not.toHaveBeenCalled();
});

it("supports file selection, retries a failed upload and refreshes the project", async () => {
  const { list, upload } = mount([]);
  await screen.findByText("Import an image, or drop or paste one here.");
  vi.spyOn(picker, "pickFiles").mockResolvedValueOnce([]).mockResolvedValue([image]);
  upload.mockRejectedValueOnce(new Error("Read-only"));
  click("Import image");
  click("Import image");
  await screen.findByText("Read-only");
  expect(upload).toHaveBeenCalledExactlyOnceWith("P", image.name, image);
  list.mockResolvedValue({ assets: [asset], skipped: 0 });
  click("Import image");
  await screen.findByText(asset.path);
  expect(upload).toHaveBeenCalledTimes(2);
  expect(screen.queryByRole("alert")).toBeNull();
});

it("never silently discards extra drops or imports unsupported formats", async () => {
  const { upload } = mount([]);
  await screen.findByText("Import an image, or drop or paste one here.");
  drop(image, image);
  expect(screen.getByRole("alert").textContent).toContain("one image");
  drop(new File(["<svg/>"], "mark.svg", { type: "image/svg+xml" }));
  expect(screen.getByRole("alert").textContent).toContain("PNG");
  expect(upload).not.toHaveBeenCalled();
  drop(image);
  await waitFor(() => expect(upload).toHaveBeenCalledExactlyOnceWith("P", image.name, image));
  expect(screen.queryByRole("alert")).toBeNull();
});

it("imports pasted files and leaves text and remote URLs alone", async () => {
  const { upload } = mount([]);
  await screen.findByText("Import an image, or drop or paste one here.");
  const region = screen.getByRole("region", { name: "Project assets" });
  expect(fireEvent.paste(region, { clipboardData: { files: [], getData: () => "https://example.invalid/mark.png" } })).toBe(true);
  expect(upload).not.toHaveBeenCalled();
  expect(fireEvent.paste(region, { clipboardData: { files: [image] } })).toBe(false);
  await waitFor(() => expect(upload).toHaveBeenCalledExactlyOnceWith("P", image.name, image));
});

it("restores only explicit missing originals, leaving conflicts actionable", async () => {
  const { list, restore } = mount([{ ...asset, missing: true }]);
  await screen.findByText(asset.path);
  restore.mockRejectedValueOnce(new Error("Another file is using that name"));
  click("Restore original");
  await screen.findByText("Another file is using that name");
  expect(restore).toHaveBeenCalledExactlyOnceWith("P", "A");
  list.mockResolvedValue({ assets: [asset], skipped: 0 });
  click("Restore original");
  await waitFor(() => expect(screen.queryByText("Restore original")).toBeNull());
  expect(restore).toHaveBeenCalledTimes(2);
});

it("saves explicit credits for the viewed hash and strips private URL parts without fetching it", async () => {
  const fetch = vi.spyOn(globalThis, "fetch");
  const update = vi.spyOn(api, "updateAsset").mockResolvedValue({
    ...asset, origin: "https://example.invalid/mark", attribution: "Design studio", license: "CC BY 4.0",
  });
  mount();
  await expand();
  click("Edit details");
  const type = (name: string, value: string) => fireEvent.change(screen.getByLabelText(name), { target: { value } });
  type("Attribution", " Design studio ");
  type("License", "CC BY 4.0");
  type("Source URL", "file:///private");
  click("Save details");
  expect(screen.getByRole("alert").textContent).toContain("HTTP or HTTPS");
  expect(update).not.toHaveBeenCalled();
  type("Source URL", "https://user:test@example.invalid/mark?private=1#fragment");
  click("Save details");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(update).toHaveBeenCalledExactlyOnceWith("P", "A", {
    hash: current, origin: "https://example.invalid/mark", attribution: "Design studio", license: "CC BY 4.0", expected,
  });
  expect(screen.getByText(/Design studio/).closest("p")?.textContent).toContain("CC BY 4.0");
  expect(screen.getByText(/example.invalid/).querySelector("a")).toBeNull();
  expect(fetch).not.toHaveBeenCalled();
});

it("records generated artwork only by explicit choice and retains the original credit guard", async () => {
  const update = vi.spyOn(api, "updateAsset").mockResolvedValue({ ...asset, origin: "generated" });
  mount();
  await expand();
  click("Edit details");
  fireEvent.change(screen.getByLabelText("Source URL"), { target: { value: "https://example.invalid?private" } });
  fireEvent.click(screen.getByLabelText("Generated artwork"));
  expect((screen.getByLabelText("Source URL") as HTMLInputElement).disabled).toBe(true);
  click("Save details");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(update).toHaveBeenCalledExactlyOnceWith("P", "A", { hash: current, origin: "generated", attribution: asset.attribution, license: "", expected });
});

it("leaves edits in place when a different revision has replaced the inspected asset", async () => {
  const update = vi.spyOn(api, "updateAsset").mockRejectedValue(new Error("Revision changed"));
  mount();
  await expand();
  click("Edit details");
  fireEvent.change(screen.getByLabelText("Attribution"), { target: { value: "Draft credit" } });
  click("Save details");
  await screen.findByText("Revision changed");
  expect(screen.getByDisplayValue("Draft credit")).toBeTruthy();
  expect(update).toHaveBeenCalledExactlyOnceWith("P", "A", { hash: current, origin: "", attribution: "Draft credit", license: "", expected });
  click("Cancel");
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("uses historical credits and dimensions, never the current revision's details, for prior hashes", async () => {
  const legacy = "d".repeat(64);
  mount([{ ...asset, revisions: [legacy, previous, current], attribution: "Current creator", history: {
    [previous]: { ...asset, attribution: "Earlier creator", bytes: 120, width: 4, height: 6, license: "Original license" },
  } }]);
  await expand();
  choose(previous);
  expect(screen.getByText(/Earlier creator/).closest("p")?.textContent).toContain("Original license");
  expect(screen.getByText(/120 bytes/).closest("button")?.textContent).toContain("4 × 6");
  expect(screen.queryByText(/Current creator/)).toBeNull();
  expect(screen.queryByText("Edit details")).toBeNull();
  choose(legacy);
  expect(screen.getByText("Source and date unknown")).toBeTruthy();
  expect(screen.getByText("Attribution unknown")).toBeTruthy();
  expect(screen.getByText("License unknown")).toBeTruthy();
  expect(screen.queryByText(/200 bytes/)).toBeNull();
  choose(current);
  expect(screen.getByText(/Current creator/)).toBeTruthy();
});

it("checks layer usage on demand, scopes results to a single revision and deep-links to each layer", async () => {
  const usage = vi.spyOn(api, "assetUsage").mockResolvedValueOnce({
    hash: current, scope: "activeDocuments", scanned: 3, skipped: 2,
    history: {
      groups: [
        { kind: "trash", count: 1, examples: ["trash/Deleted.vangogh"] },
        { kind: "versions", count: 8, examples: ["Brand logo · a2b3"] },
      ],
      incomplete: ["drafts"],
    },
    uses: [{ fileId: "F 2", fileName: "Checkout", nodeId: "4:12", nodeName: "<img src=x>" }],
  }).mockResolvedValueOnce({ hash: previous, scope: "activeDocuments", scanned: 5, skipped: 0, uses: [] });
  const show = vi.spyOn(api, "revealAsset");
  mount();
  await expand();
  expect(usage).not.toHaveBeenCalled();
  fireEvent.focus(screen.getByRole("button", { name: "Find layers" }));
  expect((await screen.findByRole("tooltip")).textContent).toContain("library revisions, versions and Trash");
  expect(screen.getByRole("tooltip").textContent).toContain("active project files");
  click("Find layers");
  const link = await screen.findByRole("link", { name: /Checkout · <img src=x>/ });
  expect(link.getAttribute("href")).toBe(location.origin + "/files/F%202?node=4%3A12");
  expect(link.querySelector("img")).toBeNull();
  expect(screen.getByText("Trash · 1")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain("Saved proposals");
  fireEvent.click(screen.getByText("Version snapshots · 8"));
  expect(screen.getByText("Brand logo · a2b3").closest("a")).toBeNull();
  expect(screen.getByText("7 more")).toBeTruthy();
  expect(usage).toHaveBeenCalledExactlyOnceWith("P", "A", current);
  expect(screen.getByRole("status").textContent).toContain("3 files checked · 2 skipped");
  choose(previous);
  expect(screen.queryByRole("link")).toBeNull();
  expect(screen.queryByText("Saved references")).toBeNull();
  expect(screen.queryByText("Reveal in folder")).toBeNull();
  expect(usage).toHaveBeenCalledTimes(1);
  click("Find layers");
  await screen.findByText(/No matching layers · 5 files checked/);
  expect(usage).toHaveBeenLastCalledWith("P", "A", previous);
  expect(show).not.toHaveBeenCalled();
});

it("reveals only a present current original on explicit request and allows retry after a conflict", async () => {
  const show = vi.spyOn(api, "revealAsset").mockRejectedValueOnce(new Error("Original changed")).mockResolvedValue(undefined);
  const { list } = mount();
  await expand();
  expect(show).not.toHaveBeenCalled();
  click("Reveal in folder");
  await screen.findByText("Original changed");
  expect(show).toHaveBeenCalledExactlyOnceWith("P", "A");
  click("Reveal in folder");
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  list.mockResolvedValue({ assets: [{ ...asset, missing: true }], skipped: 0 });
  fireEvent.click(screen.getByRole("button", { name: /^Refresh/ }));
  await screen.findByText("Restore original");
  expect(screen.queryByText("Reveal in folder")).toBeNull();
  expect(screen.getByText("Find layers")).toBeTruthy();
  expect(show).toHaveBeenCalledTimes(2);
});

it("does not report a failed or mismatched scan as an empty result", async () => {
  vi.spyOn(api, "assetUsage").mockRejectedValueOnce(new Error("Unable to read files"))
    .mockResolvedValue({ hash: previous, scope: "activeDocuments", scanned: 1, skipped: 0, uses: [] });
  mount();
  await expand();
  click("Find layers");
  await screen.findByText("Unable to read files");
  click("Find layers");
  await screen.findByText(/Could not verify the scan/);
  expect(screen.queryByText(/No matching layers/)).toBeNull();
});

it("loads a pinned text preview only when asked and leaves Markdown and links inert", async () => {
  const body = "<img src='https://outside.invalid'> [Pay](https://example.org/)";
  const read = vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response(body, { headers: { "content-type": "text/plain; charset=utf-8" } }));
  const { container } = mount([{ ...asset, mime: "text/markdown", path: "references/total.md" }]);
  await expand("references/total.md");
  expect(read).not.toHaveBeenCalled();
  click("Preview text");
  expect((await screen.findByText(body)).tagName).toBe("PRE");
  expect(read).toHaveBeenCalledExactlyOnceWith("/api/projects/P/assets/A/preview?hash=" + current);
  expect(container.querySelector("img,a")).toBeNull();
  click("Close preview");
  await waitFor(() => expect(screen.queryByText(body)).toBeNull());
});
