import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { keys } from "../api/queries";
import type { LensPlan, LensRun } from "../api/types";
import { commandsSentence, lineParts, lineShows, staleBuild, upsertRun } from "./lens";

const run = (id: string, status: LensRun["status"]): LensRun => ({
  id,
  projectId: "P",
  fileId: "F",
  source: { path: "/x" },
  status,
  line: "",
  details: [],
  rung: null,
  screens: { done: 0, total: null },
  routes: [],
  startedAt: "",
  finishedAt: null,
});
const plan = (p: Partial<LensPlan>): LensPlan => ({ source: { path: "/x" }, name: "x", summary: "", rungs: [], commands: [], needsConsent: false, consentKey: "", alsoRuns: [], ...p });

describe("Lens helpers", () => {
  it("a late file read cannot hide the address prompt from live progress", async () => {
    const qc = new QueryClient();
    const queryKey = keys.lensRuns("F");
    const pending = qc.prefetchQuery({ queryKey, queryFn: async () => [run("R", "starting")] });
    upsertRun(qc, run("R", "needsUrl"));
    await pending;
    expect(qc.getQueryData(queryKey)).toEqual([run("R", "needsUrl")]);
  });

  it("the line shows a working or failed run; a finished one only to whoever watched it, until put away", () => {
    const none = new Set<string>();
    for (const s of ["probing", "starting", "capturing", "needsUrl", "failed"] as const) expect(lineShows(run("R", s), none, none)).toBe(true);
    expect(lineShows(run("R", "done"), none, none)).toBe(false); // opened later: history, not news
    expect(lineShows(run("R", "done"), new Set(["R"]), none)).toBe(true);
    expect(lineShows(run("R", "cancelled"), new Set(["R"]), new Set(["R"]))).toBe(false);
    expect(lineShows(run("R", "failed"), none, new Set(["R"]))).toBe(false);
    expect(lineShows(null, none, none)).toBe(false);
  });

  it("offers the older build only when it comes after running code", () => {
    expect(staleBuild(plan({ needsConsent: true, rungs: ["dev", "build", "built"], summary: "Astro app · npm · built 2 months ago" }))).toBe("Use the build from 2 months ago");
    expect(staleBuild(plan({ needsConsent: true, rungs: ["dev", "build", "built", "ask"], summary: "Astro app · npm · built 8 days ago (older than the code)" }))).toBe("Use the build from 8 days ago");
    expect(staleBuild(plan({ needsConsent: true, rungs: ["dev", "built"], summary: "Astro app" }))).toBe("Use the existing build");
    expect(staleBuild(plan({ needsConsent: true, rungs: ["built", "dev"] }))).toBeNull(); // fresh: tried first anyway
    expect(staleBuild(plan({ needsConsent: true, rungs: ["dev", "build"] }))).toBeNull();
    expect(staleBuild(plan({ needsConsent: false, rungs: ["dev", "built"] }))).toBeNull();
  });

  it("commands read as a sentence, in mono; a line's `commands` too", () => {
    expect(commandsSentence(["npm install", "npm run dev"])).toEqual([
      { text: "npm install", mono: true },
      { text: ", then ", mono: false },
      { text: "npm run dev", mono: true },
    ]);
    expect(commandsSentence(["a", "b", "c"]).map((p) => p.text).join("")).toBe("a, b, then c");
    // A fallback (the build, if the dev server doesn't start) isn't a next step.
    expect(commandsSentence(["npm run dev -- --port <port>", "npm run build -- --outDir '<build dir>'"], 1).map((p) => p.text).join("")).toBe(
      "npm run dev -- --port <port> (if that doesn't start: npm run build -- --outDir '<build dir>')",
    );
    expect(commandsSentence(["npm ci", "npm run dev", "npm run build"], 2).map((p) => p.text).join("")).toBe("npm ci, then npm run dev (if that doesn't start: npm run build)");
    // The server's placeholders (`<port>`, `<build dir>`) stay as they are, in mono.
    expect(commandsSentence(["npm ci", "npm run dev -- --port <port>", "npx vite build --outDir <build dir>"])).toEqual([
      { text: "npm ci", mono: true },
      { text: ", ", mono: false },
      { text: "npm run dev -- --port <port>", mono: true },
      { text: ", then ", mono: false },
      { text: "npx vite build --outDir <build dir>", mono: true },
    ]);
    expect(lineParts("Starting the dev server: `npm run dev`")).toEqual([
      { text: "Starting the dev server: ", mono: false },
      { text: "npm run dev", mono: true },
    ]);
  });

  it("keeps a file's runs newest first, replacing a run in place", () => {
    const qc = new QueryClient();
    upsertRun(qc, run("R1", "capturing"));
    upsertRun(qc, run("R2", "probing"));
    upsertRun(qc, run("R1", "done"));
    expect(qc.getQueryData<LensRun[]>(keys.lensRuns("F"))!.map((r) => [r.id, r.status])).toEqual([
      ["R2", "probing"],
      ["R1", "done"],
    ]);
  });
});
