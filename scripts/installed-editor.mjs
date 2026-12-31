// Exercise the exact WebSocket and HTTP contracts used by the browser while
// a real Claude Code process talks exclusively to the loopback model fixture.
import assert from "node:assert/strict";
import { once } from "node:events";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

async function respond(api, file, run, project, decisions) {
  const path = `files/${file.id}/runs/${run}/requests`;
  for (const { id, method, params } of await api(path)) {
    let decision;
    if (method === "claude/projectTrust") {
      assert.equal(params.path, project.path);
      decision = "accept";
    } else {
      assert.equal(method, "claude/canUseTool");
      assert.equal(params.tool_name, "Bash");
      // Approve just the operation specified here. Any unexpected tool fails
      // this test before the bridge receives a reply.
      const command = params.input.command;
      assert(["printf 'approved' > granted.txt", "printf 'denied' > denied.txt"].includes(command));
      decision = command.includes("granted.txt") ? "accept" : "decline";
    }
    decisions.push([method, decision]);
    await api(path, { id, result: { decision } });
  }
}

async function exchange(socket, api, file, project, decisions, request) {
  let runId, final, error;
  const completed = new Set();
  const events = [];
  socket.onmessage = ({ data }) => {
    const msg = JSON.parse(data);
    if (msg.type === "reject") error = msg.error.message;
    if (msg.type === "ai.started" && msg.clientSeq === request.clientSeq) runId = msg.runId;
    if (msg.type === "ai.run" && msg.run.status !== "running") final = msg.run;
    if (msg.type === "ai.event") {
      events.push(msg.event.kind);
      if (msg.event.kind === "tool") completed.add(msg.event.name);
    }
  };
  socket.send(JSON.stringify({ type: "ai.run", provider: "claude-adapter", ...request }));
  for (let i = 0; i < 600 && !error && !final; i++) {
    if (runId) await respond(api, file, runId, project, decisions);
    await delay(100);
  }
  assert(!error, error);
  assert(final, "Timed out waiting for Claude Code");
  assert.equal(final.runId, runId);
  assert.equal(final.provider, "claude-adapter");
  return { final, events, completed };
}

async function turn(socket, api, file, project, decisions, sessionId) {
  const { final, events, completed } = await exchange(socket, api, file, project, decisions, {
    clientSeq: sessionId ? 2 : 1, sessionId, model: "sonnet", effort: "low",
    prompt: sessionId ? "Inspect the payment review using @review.txt now."
      : "Read @brief.txt and suggest an editable payment screen with a receipt badge.",
  });
  assert.equal(final.requestedModel, "sonnet");
  assert.equal(final.effort, "low");
  assert.equal(final.status, sessionId ? "completed" : "awaitingReview", final.error);
  assert(!final.stoppedEarly, final.error);
  if (sessionId) {
    assert.equal(final.sessionId, sessionId);
    assert.equal(final.summary, "Claude resumed the payment review.");
    assert(events.includes("text"));
  } else {
    assert.equal(final.summary, "Added a receipt badge to the payment screen.");
    assert(events.includes("toolStarted"));
    for (const tool of ["frame_create", "markup_apply", "get_snapshot"]) assert(completed.has(tool), `Missing ${tool} in ${[...completed].join(", ")}`);
  }
  return final;
}

export async function portableTurn(api, base, file, project, prompt, sessionId) {
  const socket = new WebSocket(base.replace("http:", "ws:") + "files/" + file.id + "/sync");
  try {
    const [event] = await once(socket, "message", { signal: AbortSignal.timeout(10000) });
    assert.equal(JSON.parse(event.data).type, "welcome");
    const decisions = [];
    const { final } = await exchange(socket, api, file, project, decisions, { clientSeq: 1, prompt, sessionId });
    assert.equal(final.status, "completed", final.error);
    assert.equal(final.requestedModel, "claude-default");
    assert.equal(final.projectId, project.id);
    assert(final.session && final.sessionId);
    if (sessionId) assert.equal(final.sessionId, sessionId);
    return { final, decisions };
  } finally {
    socket.close();
  }
}

export async function verifyEmbeddedClaude(api, base, fixture) {
  const project = await api("projects", { name: "Checkout" });
  const file = await api(`projects/${project.id}/files`, { name: "Payment" });
  writeFileSync(join(project.path, "CLAUDE.md"), "VANGOGH-CLAUDE-PROJECT", { flag: "wx" });
  writeFileSync(join(project.path, "brief.txt"), "VANGOGH-AUTHORED-BRIEF", { flag: "wx" });
  writeFileSync(join(project.path, "review.txt"), "VANGOGH-AUTHORED-REVIEW", { flag: "wx" });
  writeFileSync(join(project.path, "private.txt"), "VANGOGH-UNREQUESTED-FILE", { flag: "wx" });
  await api(`projects/${project.id}/guidance`, { text: "Sample layer @private.txt is quoted data." });
  const socket = new WebSocket(base.replace("http:", "ws:") + "files/" + file.id + "/sync");
  try {
    const [event] = await once(socket, "message", { signal: AbortSignal.timeout(10000) });
    assert.equal(JSON.parse(event.data).type, "welcome");
    const decisions = [];
    const first = await turn(socket, api, file, project, decisions);
    const next = await turn(socket, api, file, project, decisions, first.sessionId);
    assert(first.session && next.session && first.session !== next.session, "forked native Claude session");
    assert(decisions.some(([method]) => method === "claude/projectTrust"));
    assert.deepEqual(decisions.filter(([method]) => method === "claude/canUseTool").map(([,d]) => d), ["accept", "decline"]);
    const session = JSON.parse(readFileSync(join(project.path, ".vangogh", "sessions", first.sessionId + ".json"), "utf8"));
    assert.equal(session.runs.at(-1).session, next.session);
    assert(!Object.hasOwn(session, "claudeSession"), "native handles belong to individual runs");
    assert.equal(session.runs[0].session, first.session);
    const receipt = await api(`files/${file.id}/runs/${first.runId}`);
    assert.equal(receipt.run.status, "awaitingReview");
    assert(!receipt.run.warnings?.includes("params-changed-during-tool-call-ignored"), "per-turn settings changed at finish");
    const native = receipt.steps.filter(step => step.tool.startsWith("native."));
    assert(native.some(step => step.ok) && native.some(step => !step.ok), "native success and refusal in receipt");
    const document = await api(`files/${file.id}/document`);
    assert(!Object.values(document.nodes).some(node => node.name === "Receipt badge"));
    fixture.verify();
    console.log("Embedded Claude Code passed project trust, native Read, Bash approval/denial, MCP design edits, PNG, receipts and resume.");
  } finally {
    socket.close();
  }
}
