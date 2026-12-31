import { afterEach, describe, expect, it, vi } from "vitest";
import { fetchFontFile, fetchFallbackFonts } from "./fonts";
import { httpApi } from "./http";
import { ApiError } from "./types";

const answer = (status: number, body: unknown) =>
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } })));

afterEach(() => vi.unstubAllGlobals());

describe("the HTTP client", () => {
  it("keeps what a refusal carries on its error object (409 consent_required's plan, looks_like_codebase's path)", async () => {
    const plan = { source: { path: "/c/shop" }, name: "shop", summary: "Vite app · npm", rungs: ["dev", "ask"], commands: ["npm ci", "npm run dev -- --port <port>"], needsConsent: true, consentKey: "k1", alsoRuns: [] };
    answer(409, { error: { code: "consent_required", message: "Opening it runs its code: …", plan } });
    const err = await httpApi.lensOpen({ path: "/c/shop" }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ status: 409, code: "consent_required", message: "Opening it runs its code: …", data: { plan } });
    answer(409, { error: { code: "looks_like_codebase", message: "looks like a codebase", path: "/c/shop" } });
    await expect(httpApi.openFolder("/c/shop/")).rejects.toMatchObject({ code: "looks_like_codebase", data: { path: "/c/shop" } });
  });

  it("sends a yes with the plan's consent key, and Open folder's override only when chosen", async () => {
    answer(200, {});
    const sent = () => JSON.parse(String((vi.mocked(fetch).mock.calls.at(-1)![1] as RequestInit).body));
    await httpApi.lensOpen({ path: "/c/shop", consent: true, consentKey: "k1" });
    expect(sent()).toEqual({ path: "/c/shop", consent: true, consentKey: "k1" });
    await httpApi.openFolder("/c/shop");
    expect(sent()).toEqual({ path: "/c/shop" });
    await httpApi.openFolder("/c/shop", { asFolder: true });
    expect(sent()).toEqual({ path: "/c/shop", asFolder: true });
    await httpApi.openFolder("/c/shop", { relink: "reviewed" });
    expect(sent()).toEqual({ path: "/c/shop", relink: "reviewed" });
  });

  it("routes native replies exactly once to the given file and run", async () => {
    const path = "/api/files/file%20A/runs/r%231/requests";
    const request = { id: "approval", method: "item/commandExecution/requestApproval", params: { command: "ls" } };
    answer(200, [request]);
    expect(await httpApi.nativeRequests("file A", "r#1")).toEqual([request]);
    expect(fetch).toHaveBeenCalledWith(path, expect.objectContaining({ method: "GET" }));
    answer(409, { error: { code: "expired", message: "Already answered" } });
    const result = { decision: "decline" };
    await expect(httpApi.nativeReply("file A", "r#1", request.id, result)).rejects.toMatchObject({ code: "expired" });
    expect(fetch).toHaveBeenCalledExactlyOnceWith(path, expect.objectContaining({ method: "POST", body: JSON.stringify({ id: request.id, result }) }));
  });

  it("saves a workspace preference separately from the active folder", async () => {
    answer(200, { root: "/old", savedRoot: "/new", restartRequired: true });
    await expect(httpApi.saveWorkspace("/new")).resolves.toMatchObject({ root: "/old", restartRequired: true });
    expect(fetch).toHaveBeenCalledWith("/api/workspace/settings", expect.objectContaining({ method: "PUT", body: JSON.stringify({ root: "/new" }) }));
  });

  it("checks access without calculating storage and keeps reconnect and restore distinct", async () => {
    answer(200, {});
    await httpApi.workspaceSettings(false);
    await httpApi.reconnectWorkspace();
    await httpApi.reconnectProject("/media/Checkout");
    await httpApi.restoreBackup("/archive/Checkout");
    await httpApi.clearWorkspaceCache();
    expect(fetch).toHaveBeenNthCalledWith(1, "/api/workspace/settings?storage=false", expect.objectContaining({ method: "GET" }));
    expect(fetch).toHaveBeenNthCalledWith(2, "/api/workspace/reconnect", expect.objectContaining({ method: "POST", body: "{}" }));
    expect(fetch).toHaveBeenNthCalledWith(3, "/api/projects/open", expect.objectContaining({ method: "POST", body: JSON.stringify({ path: "/media/Checkout", reconnect: true }) }));
    expect(fetch).toHaveBeenNthCalledWith(4, "/api/workspace/restore", expect.objectContaining({ method: "POST", body: JSON.stringify({ directory: "/archive/Checkout" }) }));
    expect(fetch).toHaveBeenNthCalledWith(5, "/api/workspace/cache/clear", expect.objectContaining({ method: "POST", body: "{}" }));
  });

  it("sends the reviewed revision only when manually starting a saved direction", async () => {
    const path = "/api/projects/Project%201/sessions/P%2F2/direction/A%233";
    answer(200, { runId: "second", sessionId: "P/2" });
    await expect(httpApi.resumeDirection("Project 1", "P/2", "A#3", "hash")).resolves.toMatchObject({ runId: "second" });
    await httpApi.cancelDirection("Project 1", "P/2", "A#3");
    expect(fetch).toHaveBeenNthCalledWith(1, path, expect.objectContaining({ method: "POST", body: JSON.stringify({ revision: "hash" }) }));
    expect(fetch).toHaveBeenNthCalledWith(2, path, expect.objectContaining({ method: "DELETE", body: undefined }));
  });

  it("routes guidance edits to the project and decision, with no client-only fields", async () => {
    answer(200, { brief: "", decisions: [] });
    const path = "/api/projects/Checkout%201/guidance";
    const decision = { text: "Use tokens" };
    await httpApi.changeGuidance("Checkout 1", { kind: "brief", brief: "Payment" });
    await httpApi.changeGuidance("Checkout 1", { kind: "remember", decision, supersedes: "D1" });
    await httpApi.changeGuidance("Checkout 1", { kind: "edit", id: "D#2", decision });
    await httpApi.changeGuidance("Checkout 1", { kind: "forget", id: "D#2" });
    expect(fetch).toHaveBeenNthCalledWith(1, path, expect.objectContaining({ method: "PUT", body: JSON.stringify({ brief: "Payment" }) }));
    expect(fetch).toHaveBeenNthCalledWith(2, path, expect.objectContaining({ method: "POST", body: JSON.stringify({ ...decision, supersedes: "D1" }) }));
    expect(fetch).toHaveBeenNthCalledWith(3, path + "/D%232", expect.objectContaining({ method: "PATCH", body: JSON.stringify(decision) }));
    expect(fetch).toHaveBeenNthCalledWith(4, path + "/D%232", expect.objectContaining({ method: "DELETE", body: undefined }));
  });

  it("an error body of the wrong shape still makes an ApiError", async () => {
    answer(418, { nope: true });
    await expect(httpApi.health()).rejects.toMatchObject({ status: 418, code: "http_error", message: "Request failed (418)", data: {} });
  });
});

describe("font downloads", () => {
  const face = { family: "A & B", weight: 600, italic: true };

  it("keeps the index of a face in a font collection", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("A", { headers: { "x-font-index": "2" } })));
    expect(await fetchFontFile(face)).toEqual({ bytes: new Uint8Array([65]), index: 2, managed: false });
    expect(fetch).toHaveBeenCalledWith("/api/fonts/file?family=A+%26+B&weight=600&italic=true&optional=true");
  });

  it("distinguishes missing fonts from temporary failures", async () => {
    answer(404, {});
    expect(await fetchFontFile(face)).toBeNull();
    answer(503, {});
    await expect(fetchFontFile(face)).rejects.toThrow();
  });

  it("requests the active font revision and handles an absent face before the catalog is ready", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(null, { status: 204 })));
    expect(await fetchFontFile(face, "a#2")).toBeNull();
    expect(fetch).toHaveBeenCalledWith("/api/fonts/file?family=A+%26+B&weight=600&italic=true&optional=true&revision=a%232");
  });

  it("keeps every fallback character across the server's 256-codepoint limit", async () => {
    const faces = [{ ...face, locale: "ja" }, { ...face, locale: "und" }];
    answer(200, faces);
    const text = "😀".repeat(256) + "م";
    expect(await fetchFallbackFonts(text, "b#2")).toEqual(faces);
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(fetch).toHaveBeenLastCalledWith("/api/fonts/fallback?text=%D9%85&revision=b%232");
  });

  it("preserves fallback locale and encodes the requested characters", async () => {
    const faces = [{ ...face, locale: "ja" }];
    answer(200, faces);
    expect(await fetchFallbackFonts("水+")).toEqual(faces);
    expect(fetch).toHaveBeenCalledWith("/api/fonts/fallback?text=%E6%B0%B4%2B");
  });
});

it("sends optional runtime choices on both research endpoints", async () => {
  answer(200, {});
  await httpApi.startResearch("F", { provider: "codex", model: "mini", question: "Why?" });
  await httpApi.startResearchPlan("F", "S", ["Who?"], { provider: "claude-adapter", model: "opus", afterRunId: "R1" });
  await httpApi.startResearchPlan("F", "S", ["Who?"], { afterRunId: "R2" });
  const payloads = vi.mocked(fetch).mock.calls.map(([, init]) => JSON.parse(String(init?.body)));
  expect(payloads).toEqual([{ provider: "codex", model: "mini", question: "Why?" },
    { questions: ["Who?"], provider: "claude-adapter", model: "opus", afterRunId: "R1" }, { questions: ["Who?"], afterRunId: "R2" }]);
});

it("patches asset details in the right project with the inspected hash", async () => {
  answer(200, {});
  const patch = {
    hash: "a".repeat(64), origin: "", attribution: "Designer", license: "Unknown",
    expected: { origin: "filesystem", attribution: "unknown", license: "unknown" },
  };
  await httpApi.updateAsset("P #1", "A/2", patch);
  expect(fetch).toHaveBeenCalledExactlyOnceWith("/api/projects/P%20%231/assets/A%2F2", expect.objectContaining({
    method: "PATCH", body: JSON.stringify(patch),
  }));
});
