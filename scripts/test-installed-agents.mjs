// Linux, Node 22 and debug builds of vangogh-server and vangogh-mcp.
// Exercise installed CLIs without an account or a route to a model service.
// --claude-portability runs only the managed session move and index-loss case.
// --claude-index-replacement checks a warm fork and an older restored index.
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { networkInterfaces } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

import { createClaudeFixture } from "./installed-claude.mjs";
import { codexReply, verifyCodexSteering } from "./installed-codex.mjs";
import { portableTurn, verifyEmbeddedClaude } from "./installed-editor.mjs";

const replaceIndex = process.argv.includes("--claude-index-replacement");
const portable = replaceIndex || process.argv.includes("--claude-portability") ? [] : null;
if (process.argv[2] !== "--isolated") {
  const cache = process.env.VANGOGH_TEST_PACKAGE ? undefined : execFileSync("uv", ["cache", "dir"], { encoding: "utf8" }).trim();
  const python = process.env.VANGOGH_TEST_PACKAGE ? undefined :
    execFileSync("uv", ["python", "find", "--offline", "--system", "3.12"], { encoding: "utf8" }).trim();
  const result = spawnSync("unshare", ["-Urn", process.execPath, process.argv[1], "--isolated", ...process.argv.slice(2)],
    { stdio: "inherit", env: { PATH: process.env.PATH, UV_CACHE_DIR: cache, UV_PYTHON: python, VANGOGH_TEST_PACKAGE: process.env.VANGOGH_TEST_PACKAGE } });
  if (result.error) throw result.error;
  process.exit(result.status ?? 1);
}
assert.deepEqual(Object.keys(networkInterfaces()), [], "requires a new network namespace");
execFileSync("ip", ["link", "set", "lo", "up"]);
assert.deepEqual(Object.keys(networkInterfaces()), ["lo"]);

const root = mkdtempSync("/tmp/vg-installed-");
const workspace = join(root, "workspace");
const home = join(root, "codex");
mkdirSync(join(root, "tmp"));
const env = { TMPDIR: join(root, "tmp"), HOME: root, CODEX_HOME: home, PATH: process.env.PATH };
// Only the local fixture can receive this deliberately invalid test value.
const consoleKey = "sk-ant-api03-offline-fixture-sentinel";
const base = "http://127.0.0.1:7410/api/";
const operations = [
  ["get_node", { id: "1:1" }],
  ["markup_apply", { parent: "1:1", markup: '<Rect name="Total" x=24 y=64 w=120 h=40 fill="#2540dd"/>' }],
  ["get_snapshot", { node: "1:1" }],
];
// Claude Code can defer the MCP catalog. Ask the CLI to find the tool
// before attempting a read. Leave native tool permissions unchanged.
const [outline, start, markup, finish] = ["get_outline", "start_run", "markup_apply", "finish_run"]
  .map(name => "mcp__vangogh_canvas__" + name);
const grants = [outline, start, markup, finish];
const prompt = "Suggest a receipt badge in Checkout.";
const summary = "Added a receipt badge to flag paid orders.";
let claudeCommands = [
  ["Read", { file_path: join(workspace, "Task", "brief.txt") }],
  ["ToolSearch", { query: "select:" + outline }],
  [outline, {}],
];
const claudeTurns = [];
function claudeResponse(input, res) {
  const msg = { id: "msg_" + claudeTurns.length, type: "message", role: "assistant", content: [],
    model: input.model, stop_reason: null, stop_sequence: null, usage: { input_tokens: 50, output_tokens: 10 } };
  const text = "Offline fixture done.";
  if (!input.stream) {
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ ...msg, content: [{ type: "text", text }], stop_reason: "end_turn" }));
    return;
  }
  const turn = claudeTurns.push(input);
  const action = claudeCommands[turn - 1];
  res.writeHead(200, { "Content-Type": "text/event-stream" });
  function send(type, data) {
    res.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`);
  }
  send("message_start", { message: msg });
  send("content_block_start", { index: 0, content_block: action
    ? { type: "tool_use", name: action[0], id: "toolu_" + turn, input: {} }
    : { type: "text", text: "" } });
  send("content_block_delta", { index: 0, delta: action
    ? { type: "input_json_delta", partial_json: JSON.stringify(action[1]) }
    : { type: "text_delta", text } });
  send("content_block_stop", { index: 0 });
  send("message_delta", { delta: { stop_reason: action ? "tool_use" : "end_turn", stop_sequence: null }, usage: msg.usage });
  send("message_stop", {});
  res.end();
}

async function checkClaude(project, file) {
  writeFileSync(join(project.path, "CLAUDE.md"), "CLAUDE-SENTINEL", { flag: "wx" });
  writeFileSync(join(project.path, "brief.txt"), "Checkout-brief-marker", { flag: "wx" });
  const config = { mcpServers: { vangogh_canvas: {
    command: resolve(process.env.VANGOGH_TEST_PACKAGE || "target/debug", "vangogh-mcp"),
    args: ["--server", new URL(base).origin, "--project", project.id, "--file", file.id, "--node", "1:1", "--mode", "suggest"],
  } } };
  const options = {
    cwd: project.path,
    env: { ...env, ANTHROPIC_BASE_URL: `http://127.0.0.1:${fixture.address().port}`,
      ANTHROPIC_API_KEY: "sk-ant-api03-offline", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1" },
  };
  console.log(execFileSync("claude", ["--version"], options).toString().trim());
  async function runClaude(task, permissions = []) {
    const child = spawn("claude", ["--mcp-config", JSON.stringify(config), ...permissions, "--print", task],
      { ...options, stdio: ["ignore", "ignore", "inherit"], timeout: 45000 });
    assert.equal((await once(child, "exit"))[0], 0);
    assert.equal(claudeTurns.length, claudeCommands.length + 1);
  }
  await runClaude("Read brief.txt and the canvas outline.");
  assert(JSON.stringify(claudeTurns[0]).includes("CLAUDE-SENTINEL"));
  assert(JSON.stringify(claudeTurns[1].messages.at(-1)).includes("Checkout-brief-marker"));
  assert(claudeTurns[2].tools.some(tool => tool.name === outline));
  const result = JSON.stringify(claudeTurns[3].messages.at(-1));
  // No user has granted access in this temporary profile. Headless Claude
  // Code must surface the refusal and must not include the canvas contents.
  assert(result.includes(outline) && result.includes("permission") && !result.includes("Checkout"), result.slice(0, 300));
  console.log("Installed Claude Code passed instruction discovery, native Read, MCP lookup and permission refusal.");

  // A second fresh session grants only the named canvas tools for this
  // invocation. Both the project scope and the Suggest limit still apply.
  claudeTurns.length = 0;
  claudeCommands = [
    ["ToolSearch", { query: "select:" + grants.join(",") }],
    [outline, {}],
    [start, { prompt, mode: "apply" }],
    [start, { prompt, mode: "suggest" }],
    [markup, { parent: "1:1", markup: '<Rect name="Receipt badge" x=32 y=124 w=92 h=32 fill="#177544"/>' }],
    [outline, {}],
    [finish, { summary }],
  ];
  await runClaude(prompt, ["--allowedTools", ...grants]);
  // Native reminders can follow the tool result. Match the actual call ID.
  const reply = i => {
    const block = claudeTurns[i].messages.flatMap(message => message.content)
      .find(item => item.type === "tool_result" && item.tool_use_id === "toolu_" + i);
    assert(block, "missing Claude tool result " + i);
    return JSON.stringify(block);
  };
  assert.match(reply(2), /Checkout/);
  assert.match(reply(3), /policy:.*suggest-only/);
  const id = reply(4).match(/Run ([A-Z0-9]{26}) started/)?.[1];
  assert(id, reply(4).slice(0, 400));
  assert.match(reply(5), /created/);
  assert.match(reply(6), /Receipt badge/);
  assert(reply(7).includes("Run " + id + " is waiting for review"), reply(7).slice(0, 400));
  const { run, steps } = await api("files/" + file.id + "/runs/" + id);
  assert.equal(run.status, "awaitingReview");
  assert.equal(run.summary, summary);
  assert.equal(run.mode, "suggest");
  assert.deepEqual(run.scope, ["1:1"]);
  assert(steps.some(step => step.tool === "markup_apply" && step.ok));
  const live = await api("files/" + file.id + "/document");
  assert(!Object.values(live.nodes).some(node => node.name === "Receipt badge"));
  console.log("Installed Claude Code passed scoped MCP read, Apply refusal, draft creation, inspection and review handoff.");
  return id;
}

const embedded = createClaudeFixture(root, portable);
const requests = [];
let codexRoute;
const fixture = createServer(async (req, res) => {
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  const body = Buffer.concat(chunks);
  if (req.url.startsWith("/embedded/v1/messages/count_tokens")) {
    res.end('{"input_tokens":50}');
    return;
  }
  if (req.url.startsWith("/embedded/v1/messages")) {
    assert.equal(req.headers["x-api-key"], consoleKey, "Claude Code must use the chosen billing source");
    const input = JSON.parse(body);
    res.writeHead(200, { "Content-Type": input.stream ? "text/event-stream" : "application/json" });
    res.end(embedded.reply(input));
    return;
  }
  if (!req.url.startsWith("/v1/")) {
    res.writeHead(404).end();
    return;
  }
  const input = JSON.parse(body);
  if (req.url.startsWith("/v1/messages/count_tokens")) {
    res.end('{"input_tokens":50}');
    return;
  }
  if (req.url.startsWith("/v1/messages")) return claudeResponse(input, res);
  assert(!JSON.stringify(req.headers).includes(consoleKey) && !body.includes(consoleKey), "provider credential crossed runtimes");
  if (codexRoute) return codexRoute(input, res);
  const index = requests.push(body) - 1;
  // The local model emits a fixed sequence, independent of project text.
  const call = { call_id: "call" + index, status: "completed" };
  let item;
  if (index === 0) {
    item = { ...call, type: "custom_tool_call", id: "ctc1", namespace: "functions",
      name: "exec", input: 'text(await tools.exec_command({cmd:"pwd"}))' };
  } else if (index <= operations.length) {
    const [name, args] = operations[index - 1];
    item = { ...call, type: "function_call", id: "fc" + index, name, arguments: JSON.stringify(args) };
  } else {
    item = { type: "message", id: "msg", role: "assistant", status: "completed",
      content: [{ type: "output_text", text: "Checkout total added.", annotations: [] }] };
  }
  codexReply(res, input, index)(item);
});

async function api(path, data) {
  const r = await fetch(base + path, data && {
    method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(data),
  });
  assert(r.ok, path);
  return r.status === 204 ? null : r.json();
}

let server, socket;

async function startServer() {
  server = spawn(resolve(process.env.VANGOGH_TEST_PACKAGE || "target/debug", "vangogh-server"),
    ["--workspace", workspace, "--user-dir", root, "--port", "7410"],
    { env: { ...env, UV_CACHE_DIR: process.env.UV_CACHE_DIR, UV_OFFLINE: "1", UV_PYTHON: process.env.UV_PYTHON,
      UV_PROJECT_ENVIRONMENT: join(root, "bridge-env"), CLAUDE_ADAPTER_CLAUDE_BIN: join(root, "test-claude") },
      cwd: root, stdio: ["ignore", "ignore", "inherit"] });
  await once(server, "spawn");
  for (let i = 0; i < 100 && server.exitCode === null; i++) {
    if (await api("workspace/settings").catch(() => null)) break;
    await delay(100);
  }
  assert.equal((await api("workspace/settings")).root, workspace);
}

async function status() {
  for (let i = 0; i < 150; i++) {
    const value = await api("ai/status");
    assert(!JSON.stringify(value).includes(consoleKey));
    if (!Object.values(value.runtimes).some(rt => rt.checking)) return value.runtimes;
    await delay(100);
  }
  throw Error("Installed runtimes did not finish discovery");
}

function noCredentialIn(directory) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) noCredentialIn(path);
    if (entry.isFile()) assert(!readFileSync(path).includes(consoleKey), "billing value escaped into " + path);
  }
}

async function stopServer() {
  socket?.close();
  if (server?.pid && server.exitCode === null && server.signalCode === null) {
    const stopped = once(server, "exit");
    server.kill();
    await stopped;
  }
}

async function reopen(url) {
  await stopServer();
  await startServer();
  socket = new WebSocket(url);
  const [event] = await once(socket, "message", { signal: AbortSignal.timeout(10000) });
  const msg = JSON.parse(event.data);
  assert.equal(msg.type, "welcome");
  return msg;
}

async function reviewFromEditor(type, id) {
  const accepted = Promise.withResolvers();
  const timer = setTimeout(() => accepted.reject(Error("No review acknowledgement")), 10000);
  let tx;
  socket.onmessage = ({ data }) => {
    const msg = JSON.parse(data);
    if (msg.type === "reject") accepted.reject(Error(msg.error.message));
    if (msg.type === "applied") tx = msg.tx;
    if (msg.type === "ack" && msg.clientSeq === 1) accepted.resolve(msg);
  };
  socket.send(JSON.stringify({ type, clientSeq: 1, runId: id }));
  const ack = await accepted.promise.finally(() => clearTimeout(timer));
  assert(ack.canUndo);
  return tx;
}

async function verifyInstalled() {
  writeFileSync(join(home, "config.toml"), `model_provider = "fixture"
[model_providers.fixture]
name = "offline"
base_url = "http://127.0.0.1:${fixture.address().port}/v1"
wire_api = "responses"
requires_openai_auth = false
request_max_retries = 0
stream_max_retries = 0
`);
  console.log(execFileSync("codex", ["--version"], { env, cwd: root, encoding: "utf8" }).trim());
  await startServer();
  const project = await api("projects", { name: "Task" });
  writeFileSync(join(project.path, "AGENTS.md"), "CHECKOUT-SENTINEL", { flag: "wx" });
  const file = await api(`projects/${project.id}/files`, { name: "Payment" });
  const beforeConsent = await status();
  assert.equal(beforeConsent.codex.available, false);
  assert.equal(beforeConsent["claude-adapter"].available, false);
  assert.equal(beforeConsent.codex.auth, "configured");
  assert.equal(beforeConsent["claude-adapter"].billing.source, null);
  assert.match(beforeConsent["claude-adapter"].message, /Settings → AI/);
  assert.equal(requests.length, 0);
  await api("ai/codex/billing", { allowMetered: true, source: "configured" });
  await api("ai/claude-adapter/billing", { allowMetered: true, source: "anthropic", consoleKey });
  const available = await status();
  assert.equal(requests.length, 0);
  for (const name of ["codex", "claude-adapter"]) {
    const runtime = available[name];
    assert(runtime.available, runtime.message);
    assert(Object.keys(runtime.modelChoices).length);
    assert(runtime.version);
  }
  const url = base.replace("http:", "ws:") + "files/" + file.id + "/sync";
  socket = new WebSocket(url);
  let draft = false;
  const done = Promise.withResolvers();
  socket.onclose = () => done.reject(Error("Unexpected disconnect"));
  socket.onmessage = ({ data }) => {
    const msg = JSON.parse(data);
    if (msg.type === "welcome") socket.send(JSON.stringify({ type: "exec", clientSeq: 1,
      command: "frame.create", args: { device: "phone", name: "Checkout" } }));
    if (msg.type === "ack" && msg.clientSeq === 1) socket.send(JSON.stringify({ type: "ai.run", clientSeq: 2,
      provider: "codex", prompt: "Show total", scope: ["1:1"], mode: "suggest" }));
    if (msg.type === "ai.draft" && msg.ops?.length) draft = true;
    if (msg.type === "reject" || msg.run?.status === "failed") done.reject(Error(msg.run?.error ?? msg.error.message));
    if (msg.run?.status === "awaitingReview") done.resolve(msg.run.runId);
  };
  const timer = setTimeout(() => done.reject(Error("No suggestion within 45 seconds")), 45000);
  const codexId = await done.promise.finally(() => clearTimeout(timer));
  assert(draft);
  assert.equal(requests.length, 5);
  assert(requests[0].includes("CHECKOUT-SENTINEL"));
  const output = (i) => JSON.parse(requests[i]).input.at(-1).output;
  assert(JSON.stringify(output(1)).includes(project.path), "native pwd");
  assert.equal(JSON.parse(output(2)).name, "Checkout");
  assert.match(output(3), /created/);
  assert(JSON.stringify(output(4)).includes("data:image/png;base64,"));
  const live = await api("files/" + file.id + "/document");
  assert(!Object.values(live.nodes).some(node => node.name === "Total"));
  console.log("Installed Codex passed project discovery, native pwd, layer inspection, staging and PNG feedback.");
  await verifyCodexSteering(api, base, available.codex, home, (route) => { codexRoute = route; });
  await verifyEmbeddedClaude(api, base, embedded);
  noCredentialIn(workspace);
  noCredentialIn(join(root, "logs"));
  await api("ai/claude-adapter/billing", { allowMetered: false });
  const disconnected = await status();
  assert(!disconnected["claude-adapter"].available && disconnected.codex.available);
  const claudeId = await checkClaude(project, file);

  // Review is a separate editor decision. Neither CLI can take it on the
  // user's behalf. Check both independent suggestions survive a restart.
  const before = await reopen(url);
  assert.equal(before.drafts.length, 2);
  const restarted = await status();
  assert(!restarted.codex.available && !restarted["claude-adapter"].available);
  assert(Object.values(restarted).every(rt => rt.billing.source === null));
  console.log("Explicit local billing passed isolation, disconnect, restart and credential retention checks.");
  for (const [id, name] of [[claudeId, "Receipt badge"], [codexId, "Total"]]) {
    const draft = before.drafts.find(d => d.runId === id);
    assert(draft && draft.ops.some(op => op.node?.name === name));
    assert(before.runs.some(run => run.runId === id && run.status === "awaitingReview"));
    assert(!Object.values(before.document.nodes).some(node => node.name === name));
  }
  const tx = await reviewFromEditor("ai.accept", claudeId);
  assert.deepEqual(tx.actor, { type: "agent", runId: claudeId });
  assert.equal(tx.label, summary);
  const after = await reopen(url);
  assert.deepEqual(after.drafts.map(d => d.runId), [codexId]);
  const nodes = Object.values(after.document.nodes);
  assert.equal(nodes.filter(node => node.name === "Receipt badge").length, 1);
  assert(!nodes.some(node => node.name === "Total"));
  const receipt = await api("files/" + file.id + "/runs/" + claudeId);
  assert.equal(receipt.run.status, "applied");
  assert(receipt.canRevert);
  const undo = await reviewFromEditor("ai.revert", claudeId);
  assert.equal(undo.actor.type, "user");
  const reverted = await api("files/" + file.id + "/runs/" + claudeId);
  assert.equal(reverted.run.status, "reverted");
  assert.equal(reverted.canRevert, false);
  const restored = await api("files/" + file.id + "/document");
  assert.deepEqual(restored.nodes, live.nodes);
  const pending = await api("files/" + file.id + "/runs/" + codexId);
  assert.equal(pending.run.status, "awaitingReview");
  assert.equal(requests.length, 5);
  assert.equal(claudeTurns.length, claudeCommands.length + 1);
  console.log("Editor review passed two restarts, agent attribution, undo and independent pending drafts.");
}

async function verifyPortability() {
  env.CLAUDE_ADAPTER_DATA_DIR = join(root, "bridge-data");
  mkdirSync(join(root, ".claude"));
  writeFileSync(join(root, ".claude", "settings.json"), JSON.stringify({ model: "haiku" }), { flag: "wx" });
  async function start() {
    await startServer();
    await api("ai/claude-adapter/billing", { allowMetered: true, source: "anthropic", consoleKey });
    const runtime = (await status())["claude-adapter"];
    assert(runtime.available, runtime.message);
    assert.equal(runtime.defaultModel, "claude-default");
  }
  await start();
  const project = await api("projects", { name: "Checkout" });
  const file = await api(`projects/${project.id}/files`, { name: "Review" });
  const turn = (prompt, sid) => portableTurn(api, base, file, project, prompt, sid);
  const { final: first } = await turn("Private question about checkout");
  const index = join(env.CLAUDE_ADAPTER_DATA_DIR, "sessions.sqlite3");
  const prior = join(root, "prior-index");
  const warning = "Claude Code could not resume this local session. Continued with recent project outcomes.";
  if (replaceIndex) {
    copyFileSync(index, prior);
  } else {
    await stopServer();
    const moved = join(workspace, "Été");
    renameSync(project.path, moved);
    project.path = moved;
    await start();
  }
  const { final: second, decisions } = await turn(replaceIndex ? "Continue work" : "Continue after the move", first.sessionId);
  // Change only this synthetic bridge's private index, never native CLI data.
  if (replaceIndex) {
    assert(!second.warnings?.includes(warning) && portable[1].payload.includes("Private question"));
    renameSync(prior, index);
  } else {
    assert.deepEqual(decisions, [["claude/projectTrust", "accept"]]);
    assert(second.warnings?.includes(warning));
    renameSync(index, prior);
  }
  const { final: third } = await turn("Continue after an index change", first.sessionId);
  assert.equal(new Set([first.session, second.session, third.session]).size, 3);
  assert(third.warnings?.includes(warning));
  assert.equal(portable.length, 3, "one model turn per explicit send");
  for (const { model } of portable) assert.match(model, /haiku/);
  assert(portable[0].payload.includes("Private question"));
  for (const { payload } of portable.slice(replaceIndex ? 2 : 1)) {
    assert(payload.includes("Earlier design outcomes") && payload.includes(file.id));
    assert(!/Private question|Private simulated reply/.test(payload), "portable history exposed a transcript");
  }
  noCredentialIn(workspace);
  noCredentialIn(join(root, "logs"));
  console.log(replaceIndex ? "Claude Code forked and recovered from a replaced index without replaying a private transcript."
    : "Claude Code retained project outcomes after move and index loss, with fresh native handles and the configured model.");
}

try {
  mkdirSync(home);
  mkdirSync(workspace);
  fixture.listen(0, "127.0.0.1");
  await once(fixture, "listening");
  writeFileSync(join(root, "test-claude"), `#!/bin/sh
export ANTHROPIC_BASE_URL=http://127.0.0.1:${fixture.address().port}/embedded
export CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 CLAUDE_CODE_MAX_RETRIES=0 API_TIMEOUT_MS=5000
exec claude "$@"
`, { flag: "wx", mode: 0o700 });
  if (portable) await verifyPortability();
  else await verifyInstalled();
} catch (error) {
  // Only the isolated fixture runs here. Surface provider-side tracebacks
  // before cleaning up the private directory, without printing request data.
  const log = join(root, "logs/claude-adapter.log");
  try {
    const output = readFileSync(log, "utf8").split("\n");
    const start = output.findLastIndex(line => line.includes("Traceback (most recent call last)"));
    if (start !== -1) console.error(output.slice(Math.max(start, output.length - 40)).join("\n"));
  } catch { /* The failure may have prevented bridge startup. */ }
  throw error;
} finally {
  await stopServer();
  fixture.close();
  rmSync(root, { recursive: true, force: true });
}
