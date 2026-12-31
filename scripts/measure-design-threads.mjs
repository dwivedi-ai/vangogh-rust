// Linux + Node 22. Pass a built server binary to compare versions of the same fixture.
// RSS includes the runtime, fonts and allocator. Treat timings as observations, never budgets.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { on, once } from "node:events";
import { chmodSync, writeFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { parseArgs } from "node:util";
import { checkoutFixture } from "./measure-thread-fixture.mjs";

// --large adds a deterministic 8,663-node file without a designer's project.
// --nodes 1000|10000|100000 profiles scattered edits and nested component propagation.
// Repeat --web-dist to compare bundles in fresh browsers against one server.
// --camera pending|both skips idle conversations and profiles overlays. "both"
// also measures a control before any proposals have been started.
// --camera cold measures four fresh browser starts and their second navigation.
// --crash interrupts acceptance while the Activity directory is unavailable.
const { values: { large, crash, nodes, camera, "web-dist": bundles = [] }, positionals } = parseArgs({
  options: {
    large: { type: "boolean" }, crash: { type: "boolean" }, nodes: { type: "string" },
    camera: { type: "string" }, "web-dist": { type: "string", multiple: true },
  },
  allowPositionals: true,
});
const scale = Number(nodes ?? 0);
if (positionals.length > 1 || (bundles.length && !scale)
    || (camera !== undefined && (!bundles.length || !["pending", "both", "cold"].includes(camera)))
    || (nodes && (large || crash || ![1000, 10000, 100000].includes(scale)))) {
  throw Error("Expected [server] [--large --crash | --nodes 1000|10000|100000 [--web-dist apps/web/dist ... [--camera pending|both|cold]]]");
}
const binary = resolve(positionals[0] ?? "target/debug/vangogh-server");
const timeout = scale ? 120_000 : 10_000;
const probe = createServer().listen(0, "127.0.0.1");
await once(probe, "listening");
const { port } = probe.address();
await new Promise((done) => probe.close(done));
const url = `http://127.0.0.1:${port}/api/`;
const root = mkdtempSync(join(tmpdir(), "vg-measure-"));
const workspace = join(root, "workspace");
let server;

async function api(path, data) {
  const response = await fetch(url + path, {
    ...(data && { method: "POST", body: JSON.stringify(data), headers: { "content-type": "application/json" } }),
    signal: AbortSignal.timeout(timeout),
  });
  if (!response.ok) throw Error(await response.text());
  return response.json();
}

async function start() {
  server = spawn(binary, ["--ai-off", "--port", String(port), "--workspace", workspace, "--user-dir", join(root, "user")],
    { env: { HOME: root, PATH: process.env.PATH }, stdio: "ignore" });
  await once(server, "spawn");
  for (let i = 0; i < 100 && server.exitCode === null; i++) {
    const info = await api("workspace").catch(() => null);
    if (info?.root === workspace) return;
    await delay(30);
  }
  throw Error("Could not verify the disposable server's workspace");
}

async function stop(signal = "SIGTERM") {
  const child = server;
  server = undefined;
  if (!child?.pid) return;
  if (child.exitCode === null && !child.signalCode) {
    const done = once(child, "exit");
    child.kill(signal);
    await done;
  }
  if (signal === "SIGTERM") assert.equal(child.exitCode, 0, "The server failed to save and shut down cleanly");
  else assert.equal(child.signalCode, signal, "The crash probe did not interrupt the server");
}

function sample(measurement) {
  const proc = (file) => readFileSync(`/proc/${server.pid}/${file}`, "utf8");
  const status = proc("status");
  const rssKiB = Number(status.match(/VmRSS:\s+(\d+)/)[1]);
  const peakKiB = Number(status.match(/VmHWM:\s+(\d+)/)[1]);
  const writeBytes = Number(proc("io").match(/^write_bytes:\s+(\d+)/m)[1]);
  console.log(JSON.stringify({ ...measurement, pid: server.pid, rssKiB, peakKiB, writeBytes }));
}

// Detect unexpected rewrites as well as additions to the design, asset or version store.
function projectFiles() {
  const root = join(workspace, "Checkout");
  const files = {};
  for (const name of readdirSync(root, { recursive: true })) {
    if (name.startsWith(".vangogh/sessions/")) continue;
    const info = statSync(join(root, name), { bigint: true });
    if (info.isFile()) files[name] = [info.ino, info.size, info.mtimeNs];
  }
  return files;
}

// Logical size is comparable across mounts. /proc write_bytes also includes allocation
// and transient writes, and can stay at zero for a memory-backed temporary directory.
function storedBytes(dir) {
  const root = join(workspace, "Checkout", ".vangogh", dir);
  return readdirSync(root, { recursive: true }).reduce((total, name) => {
    const info = statSync(join(root, name));
    return total + (info.isFile() ? info.size : 0);
  }, 0);
}

try {
  mkdirSync(workspace);
  await start();
  const project = await api("projects", { name: "Checkout" });
  const file = await api(`projects/${project.id}/files`, { name: "Payment" });
  const path = `files/${file.id}`;
  async function profile(phase) {
    for (const dist of bundles) {
      const { profileThreads } = await import("../apps/web/e2e/thread-profile.mjs");
      const browser = await profileThreads(dist, new URL(url).origin, workspace, file.id, camera === "both" ? phase : camera);
      sample({ dist, phase, browser });
    }
  }
  let drafts;
  async function open(count, idle) {
    const start = performance.now();
    const ws = new WebSocket(url.replace("http:", "ws:") + path + "/sync");
    const welcome = JSON.parse((await once(ws, "message", { signal: AbortSignal.timeout(timeout) }))[0].data);
    const openMs = performance.now() - start;
    assert.equal(welcome.drafts.length, count);
    drafts = welcome.drafts;
    sample({ openMs, idle, pending: count, draftBytes: Buffer.byteLength(JSON.stringify(drafts)) });
    return ws;
  }
  let ws = await open(0);
  ws.send(JSON.stringify({ type: "exec", clientSeq: 1, command: "frame.create", args: { device: "phone", name: "Checkout" } }));
  async function ack(seq, type = "ack") {
    const signal = AbortSignal.timeout(timeout);
    for await (const [event] of on(ws, "message", { signal })) {
      const result = JSON.parse(event.data);
      if (result.type === "reject") throw Error(result.error.message);
      if (result.type === type && result.clientSeq === seq) return result;
    }
  }
  await ack(1);
  let targets;
  if (scale) {
    let clientSeq = 1;
    const expand = await checkoutFixture(async (command, args) => {
      ws.send(JSON.stringify({ type: "exec", clientSeq: ++clientSeq, command, args }));
      return (await ack(clientSeq)).select;
    }, scale);
    ws.close();
    await stop();
    const name = join(workspace, "Checkout", "Payment.vangogh");
    const data = JSON.parse(readFileSync(name, "utf8"));
    targets = expand(data);
    assert.equal(Object.keys(data.nodes).length, scale);
    writeFileSync(name, JSON.stringify(data));
    await start();
    ws = await open(0);
    sample({ nodes: scale, instances: targets.scattered.length, fileBytes: statSync(name).size });
  }
  if (large) {
    ws.send(JSON.stringify({ type: "exec", clientSeq: 2, command: "shape.createRectangle",
      args: { parent: "1:1", name: "Item", x: 0, y: 0, w: 3, h: 3 } }));
    const rect = (await ack(2)).select[0];
    ws.close();
    await stop();
    const name = join(workspace, "Checkout", "Payment.vangogh");
    const data = JSON.parse(readFileSync(name, "utf8"));
    const source = data.nodes[rect];
    assert.equal(source.kind, "rectangle");
    for (let i = 1; i < 8660; i++) {
      const id = "2:" + i;
      data.nodes[id] = { ...source, id, index: "W" + String(i).padStart(4, "0") + "V",
        transform: { ...source.transform, e: i % 80 * 4, f: Math.floor(i / 80) * 4 } };
    }
    assert.equal(Object.keys(data.nodes).length, 8663);
    writeFileSync(name, JSON.stringify(data));
    await start();
    ws = await open(0);
    const { nodes } = await api(path + "/document");
    assert.equal(Object.keys(nodes).length, 8663);
    sample({ nodes: Object.keys(nodes).length, fileBytes: readFileSync(name).length });
  }
  await delay(300);
  const original = projectFiles();
  sample({ idle: 0 });
  if (camera === "both") await profile("fresh");
  const idleCount = !camera || camera === "cold" ? 100 : 0;
  for (let idle = 1; idle <= idleCount; idle++) {
    await api(`projects/${project.id}/sessions`, { name: "Design " + idle });
    if (![1, 10, 100].includes(idle)) continue;
    sample({ idle, sessionBytes: storedBytes("sessions") });
    assert.deepEqual(projectFiles(), original, "only session metadata may change");
    if (scale && (camera !== "cold" || idle === idleCount)) {
      ws.close();
      await stop();
      await start();
      ws = await open(0, idle);
      // Opening the socket allocates an editor session id and updates the project's recents.
      // Isolate those writes from the next group of idle conversations.
      const reopened = projectFiles();
      for (const name of Object.keys(reopened)) {
        if (name === "vangogh.project.json" || name.startsWith(".vangogh/ids/")) original[name] = reopened[name];
      }
      assert.deepEqual(reopened, original, "cold open must preserve designs, assets and versions");
    }
  }
  if (!scale) {
    ws.close();
    await delay(1200);
    await stop();
    await start();
    ws = await open(0);
  }
  const jobs = [];
  for (let active = 1; active <= 4; active++) {
    const start = performance.now();
    const result = await api(path + "/runs", { prompt: "Try direction " + active, scope: scale ? [] : ["1:1"], agent: { name: "fixture" } });
    const run = path + "/runs/" + result.runId;
    const ids = targets && (active % 2 ? targets.scattered : [targets.deep]);
    const call = ids
      ? { name: "node_setFill", input: { ids, color: active <= 2 ? "#CCDAEC" : "#CCDDEE" } }
      : { name: "node_rename", input: { id: "1:1", name: "Payment " + active } };
    const { results } = await api(run + "/calls", { calls: [call] });
    assert(results[0].ok, results[0].result);
    jobs.push(run);
    sample({ active, stageMs: performance.now() - start, contextBytes: Buffer.byteLength(result.context) });
  }
  for (const run of jobs) {
    const start = performance.now();
    const summary = jobs.indexOf(run) % 2 ? "Changed component" : "Changed dividers";
    const result = await api(run + "/finish", { summary: scale ? summary : "Renamed" });
    assert.equal(result.run.status, "awaitingReview");
    sample({ direction: jobs.indexOf(run) + 1, finishMs: performance.now() - start });
  }
  sample({ pending: jobs.length, draftStorageBytes: storedBytes("drafts") });
  ws.close();
  await delay(250);
  await stop();
  await start();
  ws = await open(jobs.length);
  if (scale) {
    let clientSeq = 0;
    for (const [i, run] of jobs.slice(0, 2).entries()) {
      const edit = i === 0 ? "scattered" : "component";
      const runId = run.split("/").at(-1);
      let draft = drafts.find((d) => d.runId === runId);
      const start = performance.now();
      if (draft.preview) {
        ws.send(JSON.stringify({ type: "ai.preview", clientSeq: ++clientSeq, runId }));
        draft = (await ack(clientSeq, "ai.preview")).draft;
        sample({ edit, previewMs: performance.now() - start });
      }
      assert.equal(draft.ops.length, targets.scattered.length + i);
      const accept = performance.now();
      ws.send(JSON.stringify({ type: "ai.accept", clientSeq: ++clientSeq, runId }));
      await ack(clientSeq);
      sample({ edit, ops: draft.ops.length, acceptMs: performance.now() - accept });
    }
    await profile("pending");
  }
  if (crash) {
    const runs = join(workspace, "Checkout", ".vangogh", "runs");
    const runId = jobs[0].split("/").at(-1);
    const log = join(runs, file.id + ".jsonl");
    const pending = join(runs, file.id + ".pending");
    assert.notEqual(process.getuid(), 0, "Run the read-only storage test as a regular user");
    async function interrupt(type, clientSeq) {
      // Block both the JSONL append and the pending receipt fallback.
      mkdirSync(runs, { recursive: true });
      // Undo must still be able to read the applied receipt after restart.
      writeFileSync(log, "", { flag: "a" });
      const original = readFileSync(log);
      chmodSync(log, 0o400);
      writeFileSync(pending, "unavailable", { flag: "wx" });
      ws.send(JSON.stringify({ type, clientSeq, runId }));
      await ack(clientSeq);
      await stop("SIGKILL");
      assert.deepEqual(readFileSync(log), original);
      rmSync(pending);
      chmodSync(log, 0o600);
    }
    function receipts(status) {
      const lines = readFileSync(log, "utf8").trim().split("\n");
      return lines.map(JSON.parse).filter(r => r.run.runId === runId && r.run.status === status);
    }
    await interrupt("ai.accept", 3);
    for (let restart = 1; restart <= 2; restart++) {
      await start();
      ws = await open(jobs.length - 1);
      assert.equal((await api(path + "/document")).nodes["1:1"].name, "Payment 1");
      assert.equal(receipts("applied").length, 1);
      if (restart === 1) {
        ws.close();
        await stop();
      }
    }
    await interrupt("ai.revert", 4);
    await start();
    ws = await open(jobs.length - 1);
    assert.equal((await api(path + "/document")).nodes["1:1"].name, "Checkout");
    assert.equal(receipts("applied").length, 1);
    assert.equal(receipts("reverted").length, 1);
    console.log("Recovered acceptance and Undo after separate SIGKILLs without duplicate receipts.");

    // Force a crash between the durable transaction and replacement of a
    // partially accepted draft. A concurrent edit must survive the restart,
    // dismissal of the stale remainder, a second restart and Undo run.
    const { runId: partial } = await api(path + "/runs", {
      prompt: "Adjust name and opacity", scope: ["1:1"], agent: { name: "fixture" },
    });
    const proposal = path + "/runs/" + partial;
    const { results } = await api(proposal + "/calls", { calls: [
      { name: "node_rename", input: { id: "1:1", name: "Confirm order" } },
      { name: "node_setOpacity", input: { ids: ["1:1"], opacity: 0.5 } },
    ] });
    assert.equal(results.length, 2);
    for (const result of results) assert(result.ok, result.result);
    assert.equal((await api(proposal + "/finish", { summary: "Updated checkout" })).run.status, "awaitingReview");
    ws.send(JSON.stringify({ type: "exec", clientSeq: 5, command: "node.setOpacity", args: { ids: ["1:1"], opacity: 0.75 } }));
    await ack(5);

    const dir = join(workspace, "Checkout", ".vangogh", "drafts", file.id);
    const saved = join(dir, partial + ".json");
    const initial = readFileSync(saved);
    const mode = statSync(dir).mode & 0o777;
    chmodSync(dir, 0o500);
    try {
      ws.send(JSON.stringify({ type: "ai.accept", clientSeq: 6, runId: partial, only: [{ id: "1:1", paths: ["name"] }] }));
      await ack(6);
      await stop("SIGKILL");
      assert.deepEqual(readFileSync(saved), initial, "the stale pre-commit draft was still on disk");
    } finally {
      chmodSync(dir, mode);
    }
    await start();
    ws = await open(jobs.length);
    const checkPartial = async (name) => {
      const screen = (await api(path + "/document")).nodes["1:1"];
      assert.equal(screen.name, name);
      assert.equal(screen.opacity, 0.75);
    };
    await checkPartial("Confirm order");
    const report = await api(proposal + "/conflicts");
    assert(report.pending && report.recovered && report.acceptedSome);
    assert.deepEqual(report.stale, { "1:1": ["opacity"] });
    ws.send(JSON.stringify({ type: "ai.preview", clientSeq: 7, runId: partial }));
    const { draft } = await ack(7, "ai.preview");
    assert.deepEqual(draft.ops.map((op) => [op.id, op.path]), [["1:1", "opacity"]]);
    ws.send(JSON.stringify({ type: "ai.reject", clientSeq: 8, runId: partial }));
    await ack(8);
    ws.close();
    await stop();
    await start();
    ws = await open(jobs.length - 1);
    await checkPartial("Confirm order");
    ws.send(JSON.stringify({ type: "ai.revert", clientSeq: 9, runId: partial }));
    await ack(9);
    await checkPartial("Checkout");
    const history = readFileSync(log, "utf8").trim().split("\n").map(JSON.parse).filter(r => r.run.runId === partial);
    assert.deepEqual(history.map(r => r.run.status), ["applied", "reverted"]);
    console.log("Recovered partial acceptance, preserved a concurrent edit and undid only the accepted change.");
  }
  ws.close();
} finally {
  try {
    await stop();
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}
