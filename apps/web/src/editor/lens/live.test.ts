import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type LiveApp } from "../../api";
import { POLL_MS, isCapturedScreen, resetLive, screenRoute, useLive } from "./live";

const app = (status: LiveApp["status"], extra: Partial<LiveApp> = {}): LiveApp => ({
  id: "L1",
  fileId: "F",
  status,
  line: status === "ready" ? "Live from the HTML files" : "Starting the app",
  origin: "http://localhost:4100",
  details: [],
  commands: [],
  ...extra,
});

/** Let pending promises and timers run. */
async function flush(ms = 0) {
  await vi.advanceTimersByTimeAsync(ms);
}

describe("which route a screen shows", () => {
  it("is the route it kept, or its name's for screens captured before routes were kept", () => {
    expect(screenRoute({ name: "anything", screen: { route: "/pricing" } })).toBe("/pricing");
    expect(screenRoute({ name: "x", screen: { route: "about/" } })).toBe("/about/");
    expect(screenRoute({ name: "pricing · Desktop" })).toBe("/pricing");
    expect(screenRoute({ name: "blog/hello · Phone" })).toBe("/blog/hello");
    expect(screenRoute({ name: "Home · Tablet" })).toBe("/");
    expect(screenRoute({ name: "Frame 1" })).toBe("/");
  });

  it("only screens Lens captured are live", () => {
    expect(isCapturedScreen({ name: "Home · Desktop", screen: {} })).toBe(true);
    expect(isCapturedScreen({ name: "Mine", screen: { route: "/" } })).toBe(true);
    expect(isCapturedScreen({ name: "iPhone 16 - 1", screen: {} })).toBe(false);
    expect(isCapturedScreen({ name: "Home · Desktop", screen: null })).toBe(false);
  });
});

describe("the live app's life on the canvas", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    resetLive();
  });
  afterEach(() => {
    resetLive();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("starts the file's app, reads it until it's up, and keeps it for the file's other screens", async () => {
    const open = vi.spyOn(api, "liveOpen").mockResolvedValue(app("starting"));
    const get = vi.spyOn(api, "getLive").mockResolvedValueOnce(app("starting")).mockResolvedValue(app("ready"));
    const ping = vi.spyOn(api, "livePing").mockResolvedValue(app("ready"));
    useLive.getState().enter("F", "1:2");
    await flush();
    expect(open).toHaveBeenCalledWith({ fileId: "F" });
    expect(useLive.getState().app?.status).toBe("starting");
    await flush(POLL_MS * 2);
    expect(get).toHaveBeenCalledTimes(2);
    expect(useLive.getState().app?.status).toBe("ready");

    // Another screen of the file: the same app (still running), no new start.
    useLive.getState().enter("F", "1:9");
    await flush();
    expect(useLive.getState().screenId).toBe("1:9");
    expect(open).toHaveBeenCalledTimes(1);
    expect(ping).toHaveBeenCalledWith("L1");

    // Leaving keeps the app; coming back to one the server stopped starts it again.
    useLive.getState().leave();
    expect(useLive.getState().screenId).toBeNull();
    expect(useLive.getState().app?.status).toBe("ready");
    ping.mockResolvedValue(app("stopped"));
    open.mockResolvedValue(app("ready", { id: "L2" }));
    useLive.getState().enter("F", "1:2");
    await flush();
    expect(open).toHaveBeenCalledTimes(2);
    expect(useLive.getState().app?.id).toBe("L2");
  });

  it("asks before running code, and runs it with the key it was shown", async () => {
    const open = vi
      .spyOn(api, "liveOpen")
      .mockResolvedValueOnce(app("needsConsent", { commands: ["npm run dev"], consentKey: "k1", line: "Interacting runs its code: `npm run dev`. Run it?" }))
      .mockResolvedValue(app("ready"));
    useLive.getState().enter("F", "1:2");
    await flush();
    expect(useLive.getState().app?.status).toBe("needsConsent");
    useLive.getState().consent();
    expect(useLive.getState().app?.status).toBe("starting");
    await flush();
    expect(open).toHaveBeenLastCalledWith({ fileId: "F", consent: true, consentKey: "k1" });
    expect(useLive.getState().app?.status).toBe("ready");
  });

  it("says why when there's no app, and tries again on request", async () => {
    const open = vi.spyOn(api, "liveOpen").mockRejectedValueOnce(new Error("This file wasn't opened from a codebase")).mockResolvedValue(app("ready"));
    useLive.getState().enter("F", "1:2");
    await flush();
    expect(useLive.getState().error).toMatch(/wasn't opened from a codebase/);
    useLive.getState().retry();
    await flush();
    expect(open).toHaveBeenCalledTimes(2);
    expect(useLive.getState()).toMatchObject({ error: null, app: { status: "ready" } });
  });

  it("keeps the frame's place, its last 20 errors and Space", () => {
    const s = useLive.getState();
    s.setPage({ path: "/a?b", title: "A" });
    for (let i = 0; i < 25; i++) s.addError(`e${i}`);
    s.setSpace(true);
    expect(useLive.getState()).toMatchObject({ page: { path: "/a?b", title: "A" }, space: true });
    expect(useLive.getState().appErrors).toHaveLength(20);
    expect(useLive.getState().appErrors[19]).toBe("e24");
  });
});
