import type { Commitment, RunInfo, WorkReceipt } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { checkedLine, lookAt, stagedNames, transcriptFileName, transcriptMarkdown, transcriptRun, transcriptSteps, transcriptText, unmadeSteps } from "./transcript";

const info = (over: Partial<RunInfo>): RunInfo => ({
  runId: "R", prompt: "Make it pop", skill: null, mode: "suggest", gate: null, scope: [], requestedBy: 1, status: "applied", summary: "Bolder title.", error: null, sessionId: "S",
  session: null, model: "sonnet", usage: { inputTokens: 1, outputTokens: 1 }, stepCount: 1, createdAt: "2026-10-08T10:00:00Z", finishedAt: null, ...over,
});

describe("transcriptMarkdown", () => {
  it("writes prompts, prose, steps and outcomes", () => {
    const md = transcriptMarkdown({ name: "Polish", id: "S", createdAt: "2026-10-08T09:00:00Z" }, [
      { info: info({ scope: ["1:2"], steering: ["Keep the total"] }), text: "Looking.\n\nDone.", steps: [{ tool: "text_setStyle", ok: true, summary: "ok: Bold" }] },
      { info: info({ prompt: "Why?\nReally?", status: "failed", summary: null, error: "usage limit reached" }), text: "", steps: [] },
    ], (id) => (id === "1:2" ? "Title" : id));
    expect(md).toContain("# Polish");
    expect(md).toContain("> Make it pop\n\n> Keep the total");
    expect(md).toContain("> Why?\n> Really?");
    expect(md).toContain("Scope: Title (1:2) · model sonnet");
    expect(md).toContain("Scope: whole file");
    expect(md).toContain("- ✓ `text_setStyle` ok: Bold");
    expect(md).toContain("**Applied** — Bolder title.");
    expect(md).toContain("**Failed** — usage limit reached");
    expect(md).not.toMatch(/\n{3,}/);
  });

  it("makes safe file names", () => {
    expect(transcriptFileName('Fix: "login"/cart?')).toBe("Fix- -login--cart-.md");
    expect(transcriptFileName("   ")).toBe("session.md");
  });
});

describe("work receipts", () => {
  const session = { name: "Repairs", id: "S", createdAt: "today" };
  const steps = [
    { tool: "finish", ok: false, summary: "error: Check contrast" },
    { tool: "node_setFill", ok: true, summary: "Darkened" },
    { tool: "finish", ok: true, summary: "Submitted" },
  ];
  const work: WorkReceipt = { execution: "finished", state: "checked", remaining: [], resolved: [], base: 7 };
  const saved = { ...info({ stepCount: steps.length, work }), steps, fileId: "F", text: "" };
  const events = steps.map(({ tool, ...rest }) => ({ kind: "tool" as const, name: tool, ...rest, changed: ["1:2"] }));

  it("keeps saved order when live events are lost or duplicated and keeps highlights for matching events", () => {
    for (const stream of [[events[2]!], [events[1]!, ...events], [events[1]!, events[1]!, events[2]!]]) {
      const run = transcriptRun(saved, { info: saved, events: stream, ops: [] });
      const md = transcriptMarkdown(session, [run]);
      expect(md).toContain("- ✕ `finish` error: Check contrast");
      expect(md.match(/Darkened/g)).toHaveLength(1);
      expect(md).toContain("- ✓ `finish` Submitted");
    }
    expect(transcriptRun(saved, { info: saved, events, ops: [] }).steps[1]!.changed).toEqual(["1:2"]);
    expect(transcriptRun(null, { info: saved, events, ops: [] }).steps).toHaveLength(3);
  });

  it("follows a suggestion its agent went on with", () => {
    const before = { ...saved, status: "awaitingReview" as const, createdAt: "2026-12-20T10:00:00.5Z" };
    const more = [{ kind: "tool" as const, name: "text_create", ok: true, summary: "Added a title", changed: ["1:9"] }];
    const on = { ...before, status: "running" as const, createdAt: "2026-12-20T11:00:00Z", stepCount: 4 };
    const tools = ["finish", "node_setFill", "finish", "text_create"];
    // Opened after the first stint, open all along, and once the session was read again.
    for (const [run, stream] of [[before, more], [before, [...events, ...more]], [{ ...before, ...on }, more]] as const) {
      const shown = transcriptRun(run, { info: on, events: stream, ops: [] });
      expect(shown.info.status).toBe("running");
      expect(shown.steps.map((s) => s.tool)).toEqual(tools);
    }
    expect(transcriptRun(before, { info: { ...on, stepCount: 3 }, events: [], ops: [] }).steps).toHaveLength(3);
    // Both may begin with the same step, and it ends before the session is read again.
    const same = [events.find((e) => e.kind === "tool")!];
    for (const status of ["running", "awaitingReview"] as const) {
      const shown = transcriptRun(before, { info: { ...on, status }, events: same, ops: [] });
      expect(shown.steps.map((s) => s.tool)).toEqual([...tools.slice(0, 3), same[0]!.name]);
    }
    // The socket missed that it went on.
    expect(transcriptRun({ ...before, ...on }, { info: before, events, ops: [] }).info.status).toBe("running");
  });

  it("preserves a restaged work item when a stale live receipt still has measurements", () => {
    const item = { id: "rows", expected: "Align <totals>", check: { gapY: 8 } };
    const current = { ...saved, status: "awaitingReview" as const, work: { ...work, state: "unverified" as const,
      commitments: [{ ...item, targets: [], result: { state: "unverified" as const, reason: "Recheck the updated design." } }] } };
    const live = { info: { ...current, work: { ...work, commitments: [{ ...item, targets: ["2:1", "2:2"],
      result: { state: "passed" as const, subjects: 2 } }] } }, events, ops: [] };
    const md = transcriptMarkdown(session, [transcriptRun(current, live)]);
    expect(md).toContain("Still open · Align &#60;totals&#62;");
    expect(md).not.toContain("layout passed");
    const confirmed = transcriptMarkdown(session, [transcriptRun(null, live)]);
    expect(confirmed).toContain("Submitted layout passed · 2 layers · 8 px vertical gaps");
    expect(confirmed).not.toContain("Still open");
  });

  it("names an earlier failing requirement and unmeasured parts next to the differences", () => {
    const failed = { state: "failed" as const, subjects: 6, failures: 1, unverified: "Cannot confirm ink inside 2:7.",
      examples: [{ target: "2:8", against: "2:7", property: "gapY", expected: 8, actual: 16 }] };
    const commitments = [{ id: "rows", expected: "Rows on both boards", targets: ["2:1"], check: { count: 3, gapY: 8 },
      result: failed, standing: [{ targets: ["2:1", "2:5"], check: { children: true, count: 3, gapY: 8 } }] }];
    const run = transcriptRun(null, { info: { ...saved, status: "awaitingReview" as const,
      work: { ...work, state: "partial" as const, commitments } }, events, ops: [] });
    const md = transcriptMarkdown(session, [run]);
    expect(md).toContain("vertical gap 16 px, expected 8 px");
    expect(md).toContain("Also unverified · Cannot confirm ink inside 2:7.");
    expect(md).toContain("Earlier requirement still applies · 8 px vertical gaps · 3 layers · 2:1, 2:5");
  });

  it("keeps a later saved decision when the socket was disconnected during review", () => {
    const live = { info: { ...saved, status: "awaitingReview" as const }, events, ops: [] };
    const invalidated = { ...work, state: "unverified" as const };
    const run = transcriptRun({ ...saved, work: invalidated }, live);
    expect(run.info.status).toBe("applied");
    expect(transcriptMarkdown(session, [run])).toContain("has not been verified");
    for (const state of ["unverified", "partial"] as const) {
      const restaged = transcriptRun({ ...saved, work: { ...invalidated, state }, status: "awaitingReview" }, live);
      expect(restaged.info.work?.state).toBe(state);
    }
  });

  it("names the refused changes nothing made, only by a complete list of steps", () => {
    const info = { ...saved, work: { ...work, refused: [{ step: 0 }] } };
    expect([...unmadeSteps(info, steps)]).toEqual([0]);
    // A lost event and a repeated one leave the same count; a longer count, or a step that worked, is another list.
    expect([...unmadeSteps({ ...info, stepCount: 4 }, steps)]).toEqual([]);
    expect([...unmadeSteps(info, [steps[1]!, steps[1]!, steps[2]!])]).toEqual([]);
    expect([...unmadeSteps({ ...info, status: "running" }, steps)]).toEqual([]);
  });

  it("exports what was left on purpose, refused or unproven, with inert text", () => {
    const info = { ...saved, work: { ...work, kept: [{ layers: ["1:2"], why: "Pale in the <original>" }],
      refused: [{ step: 0, flagged: true }, { step: 1 }] } } satisfies RunInfo;
    const md = transcriptMarkdown(session, [{ info, text: "", steps: [
      { tool: "get_node", ok: false, summary: "<bad>" }, { tool: "node_setFill", ok: false, summary: "locked" }, steps[2]!,
    ] }], () => "Total");
    expect(md).toContain("- ✕ `get_node` &#60;bad&#62;");
    expect(md).toContain("Left on purpose · Pale in the &#60;original&#62; · Total");
    expect(md).toContain("1 change refused and not made");
    expect(md).toContain("A problem vanGogh found was not shown to be fixed");
  });

  it("preserves open work and interruption alongside outcomes without reopening rejected edits", () => {
    const partial: WorkReceipt = { ...work, state: "partial", remaining: ["Draw <legend>"],
      commitments: [{ id: "legend", expected: "Draw <legend>", targets: [] }] };
    const md = transcriptMarkdown(session, [
      { info: info({ work: partial, stepCount: 3 }), steps, text: "" },
      { info: info({ work: partial, status: "rejected" }), steps: [], text: "" },
      { info: info({ work: { ...work, state: "unverified" } }), steps: [], text: "" },
      { info: info({ status: "awaitingReview", stoppedEarly: "external agent disconnected" }), steps: [], text: "" },
    ]);
    expect(md.match(/Still open · Draw &#60;legend&#62;/g)).toHaveLength(1);
    expect(md).toContain("The final result has not been verified.");
    expect(md).toContain("Stopped early · external agent disconnected");
    expect(md).toContain("**Rejected**");
  });
});

it("uses all persisted actions after reconnecting to only the last step", () => {
  const files = { effect: "files", label: "Files" } as const;
  const saved = [
    { tool: "native.fileChange", native: files, summary: "Add assets/b.png", ok: true },
    { tool: "get_snapshot", summary: "Rendered", ok: true },
  ];
  const last = { kind: "tool", name: "get_snapshot", summary: "Rendered", ok: true, changed: [] } as const;
  const steps = transcriptSteps(saved, [{ ...last, changed: [] }]);
  expect(steps.map((s) => s.tool)).toEqual(["native.fileChange", "get_snapshot"]);
  expect(steps.map((s) => s.native)).toEqual([files, undefined]);
  const live = { kind: "tool", name: "native.fileChange", native: files, summary: "Add", ok: true, changed: [] } as const;
  expect(transcriptSteps([], [{ ...live, changed: [] }])[0]!.native).toEqual(files);
});

it("replaces provisional streaming text when an authoritative answer arrives", () => {
  const live = [{ kind: "text", text: "Ready to steer." }] as const;
  expect(transcriptText("Kept the total.", live)).toBe("Kept the total.");
  expect(transcriptText("Done.", live)).toBe("Done.");
  expect(transcriptText("", live)).toBe("Ready to steer.");
  expect(transcriptText("Ready", live)).toBe("Ready to steer.");
});

it("retains provenance, notices and complete answers without inserting progress into prose", () => {
  const text = transcriptText("Full answer.", [
    { kind: "toolStarted", name: "native.webSearch" },
    { kind: "text", text: "answer." },
  ]);
  const md = transcriptMarkdown({ name: "Directions", id: "S", createdAt: "now" }, [{
    info: info({ provider: "claude-adapter", requestedModel: "sonnet", model: "resolved",
      effort: "medium", warnings: ["Fresh context"] }),
    text, steps: [],
  }]);
  for (const value of ["Full answer.", "Agent claude-adapter", "Requested model sonnet", "model resolved",
    "Reasoning effort medium", "Notice · Fresh context"]) expect(md).toContain(value);
  expect(md).not.toContain("native.webSearch");
});

it("keeps tool summaries and model text inert in exported Markdown", () => {
  const md = transcriptMarkdown({ name: "[Name]", id: "S", createdAt: "today" }, [
    { info: info({ summary: "<iframe src=x>" }), text: "![x](https://example.invalid)", steps: [{ tool: "native.fileChange", ok: true, summary: "<img src=x>" }] },
  ]);
  expect(md).toContain("native.fileChange");
  expect(md).not.toMatch(/<|!\[|\[Name\]/);
});

describe("checkedLine", () => {
  const passed = (check: Commitment["check"], subjects = 3): Commitment =>
    ({ id: "a", expected: "Rows", targets: ["2:1"], check, result: { state: "passed", subjects } });
  it("names what was measured, in one line", () => {
    expect(checkedLine([passed({ count: 3, align: "left", gapY: 8 })])).toBe("Checked: 3 layers, 8 px gaps, left-aligned, all visible");
    expect(checkedLine([passed({ gapX: 4, gapY: 12 }, 1)])).toBe("Checked: 1 layer, 4 px horizontal gaps, 12 px vertical gaps, all visible");
    expect(checkedLine([passed({ align: "firstBaseline" }), passed({ count: 2 })])).toBe("Checked: 2 deliverables met, all visible");
  });
  it("asks a person only what to look at", () => {
    expect(lookAt("Hero", "unreadable")).toBe("Look at Hero: this run could not read it, so vanGogh could not check that it shows.");
    expect(lookAt("Hero", "undrawable")).toBe("Look at Hero: vanGogh could not draw it to check that it shows.");
  });
});

describe("stagedNames", () => {
  it("names layers as the run's staged changes leave them", () => {
    const names = stagedNames([
      { op: "create", node: { id: "5:1", name: "Card" } as never },
      { op: "set", id: "5:1", path: "name", value: "Pricing card" },
      { op: "set", id: "1:2", path: "name", value: "Title" },
      { op: "set", id: "1:3", path: "opacity", value: 0.5 },
    ]);
    expect(Object.fromEntries(names)).toEqual({ "5:1": "Pricing card", "1:2": "Title" });
  });
});
