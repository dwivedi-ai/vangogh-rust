// Browser performance budgets (docs/14, TODO P0.8.7, P0.8.8, P1.10.3) on the real GPU, against a
// real vangogh-server, with the Skia canvas:
//   - pan and zoom a 100k-rect page at 400 %, 100 % and fit-all: median frame ≤ 16.7 ms (60 fps;
//     frames are vsync-paced, so ≤ 17 ms allows the browser's jitter), p99 ≤ 33 ms;
//   - pointer → hit test → hover outline drawn ≤ 4 ms, also on the first move after an edit
//     (hover redraws the overlay only: no engine frame);
//   - cold load of a 10 MB file (engine cached) → interactive ≤ 2.0 s;
//   - memory with the 100k page open (JS heap + engine heap) ≤ 1 GB.
// Local only (CI has no GPU). Against a release server (`cargo build --release -p vangogh-server`) and
// a production web build (`vite preview` proxies /api like the dev server), alone, under the lock:
//   pnpm --filter @vangogh/web build
//   VANGOGH_SERVER_URL=http://127.0.0.1:<port> pnpm --filter @vangogh/web exec vite preview --port <web port> --strictPort
//   VANGOGH_WEB_URL=http://localhost:<web port> flock ~/.cache/vangogh-heavy.lock pnpm --filter @vangogh/web e2e:perf [outdir]
// The report (outdir/perf.json) has every number and the GPU string (WEBGL_debug_renderer_info).

import { writeFileSync } from "node:fs";
import { BASE, helpers, launch } from "./lib.mjs";
import { GPU_ARGS, heap, interactive, motion, percentile, renderer, round } from "./perf-probes.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch({ args: GPU_ARGS });
let fileId = "";
const { check } = helpers(page, () => fileId);

/** Fractional index keys in order: 3 base-62 digits + a non-zero digit (valid, never end in 0). */
const DIGITS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const key = (i) => DIGITS[Math.floor(i / 3844) % 62] + DIGITS[Math.floor(i / 62) % 62] + DIGITS[i % 62] + "V";

/** A page of `n` 20×20 rects on a 24 px grid (the docs/14 "100k-node page"). */
export function rectsDocument(n) {
  const node = (id, kind, parent, i, extra = {}) => ({
    id,
    kind,
    parent,
    index: key(i),
    name: id,
    visible: true,
    locked: false,
    transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 },
    size: { w: 0, h: 0 },
    opacity: 1,
    fills: [],
    strokes: [],
    strokeWeight: 0,
    cornerRadius: 0,
    clipsContent: false,
    ...extra,
  });
  const nodes = {
    "0:0": node("0:0", "document", null, 0),
    "0:1": node("0:1", "page", "0:0", 0, { name: "Page 1", page: { background: { r: 0.96, g: 0.96, b: 0.96, a: 1 } } }),
  };
  const cols = Math.ceil(Math.sqrt(n));
  for (let i = 0; i < n; i++) {
    const id = `1:${i + 1}`;
    const color = { r: ((i * 37) % 255) / 255, g: ((i * 91) % 255) / 255, b: ((i * 53) % 255) / 255, a: 1 };
    nodes[id] = node(id, "rectangle", "0:1", i, {
      transform: { a: 1, b: 0, c: 0, d: 1, e: (i % cols) * 24, f: Math.floor(i / cols) * 24 },
      size: { w: 20, h: 20 },
      fills: [{ type: "solid", color, opacity: 1, visible: true, blendMode: "normal" }],
    });
  }
  return { format: "vangogh/0", nodes };
}

async function importFile(projectId, name, doc) {
  const res = await page.request.post(`${BASE}/api/projects/${projectId}/files/import?name=${name}`, { data: doc });
  if (!res.ok()) throw new Error(`${name} import failed (HTTP ${res.status()}): ${(await res.text()).slice(0, 500)}`);
  console.log(`✓ ${name} imports`);
  return (await res.json()).id;
}

/** Pointer → hit test → hover outline in the DOM (ms), over a layer at client (x, y). */
function hover(x, y) {
  return page.evaluate(
    ([x, y]) =>
      new Promise((resolve) => {
        const root = document.querySelector("[data-canvas-root]");
        const outline = () => document.querySelector('.cv-outline[data-kind="hover"]')?.getAttribute("points") ?? null;
        const before = outline();
        const t0 = performance.now();
        const mo = new MutationObserver(() => {
          if (outline() !== before) {
            mo.disconnect();
            resolve(performance.now() - t0);
          }
        });
        mo.observe(root, { subtree: true, childList: true, attributes: true });
        root.dispatchEvent(new PointerEvent("pointermove", { clientX: x, clientY: y, bubbles: true, pointerId: 1, pointerType: "mouse", isPrimary: true }));
      }),
    [x, y],
  );
}

const report = { gpu: null, budgets: {} };
const budget = (name, value, limit, unit = "ms") => {
  report.budgets[name] = { value: round(value), limit, unit, ok: value <= limit };
  console.log(`${value <= limit ? "✓" : "✗"} ${name}: ${round(value)} ${unit} (budget ${limit} ${unit})`);
};

try {
  // Budgets are for what people run: a production build, not the dev server's unbundled modules.
  const devClient = await page.request.get(`${BASE}/@vite/client`);
  if (devClient.ok() && (devClient.headers()["content-type"] ?? "").includes("javascript")) {
    throw new Error("VANGOGH_WEB_URL serves the dev server: build the app and serve it with `vite preview` (see the header)");
  }
  // The GPU the canvas runs on.
  await page.goto(BASE);
  report.gpu = await renderer(page);
  console.log(`GPU: ${report.gpu}`);
  check(!!report.gpu && !/swiftshader|llvmpipe|no WebGL/i.test(report.gpu), "the canvas runs on a hardware WebGL renderer");
  const project = await (await page.request.post(`${BASE}/api/projects`, { data: { name: `Perf ${Date.now() % 100000}` } })).json();

  // Cold load of a 10 MB file, the engine cached (opened once before).
  const tenMb = rectsDocument(22_700);
  report.coldLoadBytes = JSON.stringify(tenMb).length;
  const small = await importFile(project.id, "10MB", tenMb);
  await interactive(page, BASE, small, "1:1");
  const loads = [];
  for (let i = 0; i < 3; i++) loads.push(await interactive(page, BASE, small, "1:1"));
  budget(`cold load, ${(report.coldLoadBytes / 1e6).toFixed(1)} MB file → interactive (median of 3)`, percentile(loads, 50), 2000);

  // The 100k page.
  fileId = await importFile(project.id, "100k", rectsDocument(100_000));
  report.load100k = round(await interactive(page, BASE, fileId, "1:1"));
  console.log(`(100k-rect page interactive in ${report.load100k} ms)`);
  const zoomTo = async (keys) => {
    for (const k of keys) await page.keyboard.press(k);
    await page.waitForTimeout(400); // settled: the next motion starts from a full frame
  };
  for (const [name, keys] of [
    ["400 %", ["Shift+0", "Control+=", "Control+=", "Control+=", "Control+="]],
    ["100 %", ["Shift+0"]],
    ["fit-all", ["Shift+1"]],
  ]) {
    await zoomTo(keys);
    const actual = await page.locator(".topbar__zoom").textContent();
    if (name !== "fit-all") check(actual === name.replace(" ", ""), `canvas reached ${name} (shown: ${actual})`);
    report.budgets[`zoom ${name}`] = actual;
    const pan = await motion(page, 120, { dx: 12 });
    budget(`pan at ${name}: median frame`, percentile(pan, 50), 17);
    budget(`pan at ${name}: p99 frame`, percentile(pan, 99), 33);
    await zoomTo(keys);
    const zoom = await motion(page, 120, { zoom: 8 });
    budget(`zoom at ${name}: median frame`, percentile(zoom, 50), 17);
    budget(`zoom at ${name}: p99 frame`, percentile(zoom, 99), 33);
  }

  // Pointer → hit test → hover outline, at 100 % over the 100k page; then right after an edit.
  await zoomTo(["Shift+0"]);
  const c = await page.locator("[data-canvas-root]").boundingBox();
  const spots = Array.from({ length: 21 }, (_, i) => ({ x: c.x + 110 + (i % 7) * 120 + 10, y: c.y + 110 + Math.floor(i / 7) * 120 + 10 }));
  const hovers = [];
  for (const s of spots) hovers.push(await hover(s.x, s.y));
  budget("pointer → hit test → hover outline (median)", percentile(hovers, 50), 4);
  const ws = new WebSocket(`${BASE.replace(/^http/, "ws")}/api/files/${fileId}/sync`);
  await new Promise((r) => (ws.onopen = r));
  const afterEdit = [];
  for (let i = 0; i < 5; i++) {
    // The fixture moves one layer. The page applies it, then the pointer moves.
    const id = `1:${50_000 + i}`;
    const before = await page.evaluate((id) => window.__vangoghTest.screenRect(id)?.x, id);
    ws.send(JSON.stringify({ type: "exec", clientSeq: i + 1, command: "node.translate", args: { ids: [id], dx: 1, dy: 0 } }));
    await page.waitForFunction(([id, x]) => window.__vangoghTest.screenRect(id)?.x !== x, [id, before]);
    afterEdit.push(await hover(spots[i].x + 1, spots[i].y + 1));
  }
  ws.close();
  budget("first hover after an edit (median of 5)", percentile(afterEdit, 50), 4);

  // Memory with the 100k page open.
  report.memory = await heap(page);
  const { jsHeap: usedSize, engine } = report.memory;
  budget("memory, 100k page (JS heap + engine)", (usedSize + engine) / 2 ** 20, 1024, "MB");

  writeFileSync(`${OUT}/perf.json`, `${JSON.stringify(report, null, 2)}\n`);
  if (errors.length) throw new Error(`console errors:\n${errors.join("\n")}`);
  const missed = Object.entries(report.budgets).filter(([, b]) => b.ok === false);
  if (missed.length) throw new Error(`over budget: ${missed.map(([n]) => n).join("; ")}`);
  console.log("\nPERF PASSED");
} catch (err) {
  console.error(err);
  writeFileSync(`${OUT}/perf.json`, `${JSON.stringify(report, null, 2)}\n`);
  await page.screenshot({ path: `${OUT}/int-perf-failure.png` }).catch(() => {});
  process.exitCode = 1;
} finally {
  await browser.close();
}
