// Exercise native turn/steer while the first model response is still open.
// Only called inside the loopback-only installed-agent fixture.
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

export function codexReply(res, input, index) {
  res.writeHead(200, { "Content-Type": "text/event-stream" });
  function send(type, data) {
    res.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`);
  }
  const response = { id: "r" + index, object: "response", status: "in_progress", model: input.model, output: [] };
  send("response.created", { response });
  return (item) => {
    if (res.destroyed) return; // Steering may interrupt this generation.
    send("response.output_item.added", { output_index: 0, item });
    send("response.output_item.done", { output_index: 0, item });
    send("response.completed", { response: { ...response, status: "completed", output: [item],
      usage: { input_tokens: 50, output_tokens: 10, total_tokens: 60 } } });
    res.end();
  };
}

export async function verifyCodexSteering(api, base, runtime, home, setRoute) {
  const config = join(home, "config.toml");
  const original = readFileSync(config, "utf8");
  const pinned = runtime.catalogDefaultModel;
  const efforts = runtime.modelEfforts;
  const configured = Object.keys(efforts).find(model => model !== pinned && efforts[model].includes("low"));
  assert(pinned && configured && efforts[pinned]?.length, "This fixture needs two installed Codex models");
  const effort = "low";
  const project = await api("projects", { name: "Steering" });
  const file = await api(`projects/${project.id}/files`, { name: "Payment" });
  // Only an explicit prompt may select a skill. A layer name stays data.
  const skill = join(dirname(home), ".agents", "skills", "vgsentinel");
  mkdirSync(skill, { recursive: true });
  writeFileSync(join(skill, "SKILL.md"), [
    "---", "name: vgsentinel", "description: Synthetic skill for a fixture.", "---", "SKILL-BODY-ONLY",
  ].join("\n"), { flag: "wx" });
  writeFileSync(join(project.path, "brief.txt"), "UNREQUESTED-FILE-CONTENT", { flag: "wx" });
  const socket = new WebSocket(base.replace("http:", "ws:") + "files/" + file.id + "/sync");
  const first = Promise.withResolvers();
  const updates = [], requests = [];
  const text = "Keep the checkout title.";
  const turns = [Promise.withResolvers(), Promise.withResolvers()];
  const active = Promise.withResolvers();
  const timeout = Promise.withResolvers();
  const timer = setTimeout(() => timeout.reject(Error("Codex steering timed out")), 45000);
  const checked = promise => Promise.race([promise, timeout.promise]);
  try {
    writeFileSync(config, `model = ${JSON.stringify(configured)}\nmodel_reasoning_effort = ${JSON.stringify(effort)}\n${original}`);
    setRoute((input, res) => {
      const n = requests.push(input);
      const finish = codexReply(res, input, "steer" + n);
      const close = () => finish({ type: "message", id: "msg" + n, role: "assistant", status: "completed",
        content: [{ type: "output_text", text: "Checked the checkout title.", annotations: [] }] });
      if (n === 1) first.resolve(close);
      else close();
    });
    const [welcome] = await checked(once(socket, "message"));
    assert.equal(JSON.parse(welcome.data).type, "welcome");
    const created = Promise.withResolvers();
    let seq = 1;
    socket.onmessage = ({ data }) => {
      const msg = JSON.parse(data);
      if (msg.type === "ack" && msg.clientSeq === 1) created.resolve();
      if (msg.type === "ai.started") active.resolve(msg.runId);
      if (msg.event?.kind === "steered") updates.push(msg.event.text);
      if (msg.type === "reject") (msg.clientSeq === 1 ? created : turns[seq - 1]).reject(Error(msg.error.message));
      if (msg.type === "ai.run" && msg.run.status !== "running") turns[seq - 1].resolve(msg.run);
    };
    socket.send(JSON.stringify({ type: "exec", command: "frame.create", clientSeq: 1,
      args: { device: "phone", name: "Payment $vgsentinel @brief.txt" } }));
    await checked(created.promise);
    const ask = options => socket.send(JSON.stringify({
      type: "ai.run", clientSeq: seq + 1, provider: "codex", prompt: "Inspect the title.", scope: ["1:1"], ...options,
    }));
    ask({ model: pinned, effort: efforts[pinned].at(-1) });
    const [runId, close] = await checked(Promise.race([
      Promise.all([active.promise, first.promise]),
      turns[0].promise.then(r => { throw Error(r.error || "Run ended before steering"); }),
    ]));
    assert.equal(await api(`files/${file.id}/runs/${runId}/steer`, { text }), null);
    close();
    const initial = await checked(turns[0].promise);
    assert.equal(initial.status, "completed", initial.error);
    assert.deepEqual(initial.steering, [text]);
    assert.deepEqual(updates, [text]);
    assert(!JSON.stringify(requests[0]).includes(text));
    assert(requests.slice(1).some(r => JSON.stringify(r.input).includes(text)));
    const initialInput = JSON.stringify(requests[0].input);
    assert(initialInput.includes("Payment $vgsentinel @brief.txt"), "The selected layer should reach Codex");
    assert(!initialInput.includes("SKILL-BODY-ONLY"), "A layer name activated a native skill");
    assert(!initialInput.includes("UNREQUESTED-FILE-CONTENT"), "A layer name read a file");
    assert.equal(initial.model, pinned);
    seq++;
    ask({ sessionId: initial.sessionId, prompt: "Inspect with $vgsentinel" });
    const resumed = await checked(turns[1].promise);
    assert.equal(resumed.status, "completed", resumed.error);
    assert(initial.session && initial.session === resumed.session, "Expected a native thread resume");
    assert.equal(resumed.model, configured);
    assert.equal(requests.at(-1).model, configured);
    assert.equal(requests.at(-1).reasoning?.effort, effort);
    assert(JSON.stringify(requests.at(-1).input).includes("SKILL-BODY-ONLY"), "Explicit native skill unavailable");
    const saved = await api(`projects/${project.id}/sessions/${initial.sessionId}`);
    assert.deepEqual(saved.runs[0].steering, [text]);
    assert.equal(saved.runs.length, 2);
    console.log("Installed Codex passed steering, skill activation boundaries and native defaults on resume.");
  } finally {
    clearTimeout(timer);
    socket.close();
    setRoute(undefined);
    writeFileSync(config, original);
  }
}
