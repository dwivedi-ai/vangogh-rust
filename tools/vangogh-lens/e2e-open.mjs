#!/usr/bin/env node
// Lens Slice A end to end through the API (real Chrome, real dev servers): open codebases on a
// running vangogh-server and check that every screen arrives.
//
//   node tools/vangogh-lens/e2e-open.mjs --server http://127.0.0.1:7451 \
//        ~/.cache/vangogh-lens/kit=30 ~/.cache/vangogh-lens/spa=36 [path[=screens] …] [--url-on-ask URL]
//
// Per codebase: probe (plan + commands), open with consent, follow `lens.progress` on the file's
// socket until the run ends, then count the file's screens (and their device variants). `=N`
// fails the check unless exactly N screens arrived. Prints one JSON report per codebase and exits
// non-zero when a check fails.

const args = process.argv.slice(2);
const opt = (k) => {
  const i = args.indexOf(`--${k}`);
  return i >= 0 ? args.splice(i, 2)[1] : undefined;
};
const server = opt("server") ?? "http://127.0.0.1:7451";
const timeoutS = Number(opt("timeout") ?? 900);

async function api(method, path, body) {
  const r = await fetch(server + path, {
    method,
    headers: body ? { "content-type": "application/json" } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  return { status: r.status, body: await r.json().catch(() => null) };
}

async function follow(run) {
  const ws = new WebSocket(`${server.replace(/^http/, "ws")}/api/files/${run.fileId}/sync`);
  const lines = [];
  let last = run;
  const ended = (r) => ["done", "failed", "cancelled", "needsUrl"].includes(r.status);
  return new Promise((resolve) => {
    const finish = () => {
      clearTimeout(timer);
      ws.close();
      resolve({ run: last, lines });
    };
    const note = (r) => {
      last = r;
      if (lines.at(-1) !== r.line) lines.push(r.line);
      if (ended(r)) finish();
    };
    const timer = setTimeout(finish, timeoutS * 1000);
    ws.onmessage = (m) => {
      const v = JSON.parse(m.data);
      if (v.type === "lens.progress" && v.run.id === run.id) note(v.run);
    };
    // What happened before the socket opened.
    ws.onopen = async () => note((await api("GET", `/api/lens/runs/${run.id}`)).body);
  });
}

let failed = false;
for (const spec of args) {
  const [path, want] = spec.split("=");
  const t0 = performance.now();
  const plan = (await api("POST", "/api/lens/probe", { path })).body;
  const opened = await api("POST", "/api/lens/open", { path, consent: true, again: true });
  if (opened.status !== 202 && opened.status !== 200) {
    console.log(JSON.stringify({ path, plan, error: opened.body }));
    failed = true;
    continue;
  }
  const { run, lines } = await follow(opened.body.run);
  const doc = (await api("GET", `/api/files/${run.fileId}/document`)).body;
  const nodes = Object.values(doc.nodes);
  const page = nodes.find((n) => n.kind === "page");
  const screens = nodes.filter((n) => n.parent === page.id);
  const variants = screens.filter((n) => n.screen?.variantOf).length;
  const layers = nodes.length;
  const firstScreen = run.details.find((d) => d.startsWith("First screen"));
  const report = {
    path,
    plan: { summary: plan.summary, rungs: plan.rungs, commands: plan.commands },
    status: run.status,
    rung: run.rung,
    lines,
    screens: screens.length,
    variants,
    layers,
    routes: run.routes.length,
    routesFailed: run.routes.filter((r) => r.state !== "captured").map((r) => `${r.path} ${r.state}${r.error ? ": " + r.error : ""}`),
    firstScreen,
    totalS: Math.round((performance.now() - t0) / 100) / 10,
    load: (await import("node:os")).loadavg().map((l) => l.toFixed(1)).join(" "),
  };
  if (want && Number(want) !== screens.length) {
    report.check = `expected ${want} screens`;
    failed = true;
  }
  if (run.status !== "done" && want) failed = true;
  console.log(JSON.stringify(report, null, 2));
}
process.exit(failed ? 1 : 0);
