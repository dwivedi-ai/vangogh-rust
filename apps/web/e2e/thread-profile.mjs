// Optional GPU observations for the synthetic, file-backed thread benchmark.
// Standard performance budgets still run through perf.mjs on its fixed fixtures.
import assert from "node:assert/strict";
import { resolve } from "node:path";
import { preview } from "vite";
import { launch } from "./lib.mjs";
import { GPU_ARGS, heap, interactive, motion, percentile, renderer, round } from "./perf-probes.mjs";

// Instrument a separate motion pass. Keep the 120 measured pan and zoom
// frames free of DevTools sampling overhead.
async function cameraCost(page) {
  const cdp = await page.context().newCDPSession(page);
  try {
    await cdp.send("Performance.enable");
    const durations = async () => Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map(({ name, value }) => [name, value]));
    const before = await durations();
    await motion(page, 60, { zoom: 8 });
    const after = await durations();
    const ms = (metric) => round(1000 * (after[metric] - before[metric]));
    const counts = await page.evaluate(() => ({
      elements: document.getElementsByTagName("*").length,
      headers: document.querySelectorAll(".screen-header").length,
      changed: document.querySelectorAll(".cv-ai[data-kind='changed']").length,
    }));
    return { ...counts, frames: 60, scriptMs: ms("ScriptDuration"), styleMs: ms("RecalcStyleDuration"), layoutMs: ms("LayoutDuration") };
  } finally {
    await cdp.detach();
  }
}

export async function profileThreads(dist, target, workspace, file, cameraPhase) {
  const web = await preview({
    root: resolve(import.meta.dirname, ".."),
    configFile: false,
    build: { outDir: resolve(dist) },
    preview: { host: "127.0.0.1", port: 0, strictPort: true, proxy: { "/api": { target, ws: true } } },
  });
  try {
    const base = `http://127.0.0.1:${web.httpServer.address().port}`;
    assert.equal((await (await fetch(base + "/api/workspace")).json()).root, workspace);
    if (cameraPhase === "cold") {
      const starts = [];
      for (let i = 0; i < 4; i++) {
        const { browser, page, errors } = await launch({ args: GPU_ARGS });
        try {
          const coldMs = round(await interactive(page, base, file, "1:1"));
          const warmMs = round(await interactive(page, base, file, "1:1"));
          assert.doesNotMatch(await renderer(page), /swiftshader|llvmpipe|no WebGL/i);
          assert.deepEqual(errors, []);
          starts.push({ coldMs, warmMs });
        } finally {
          await browser.close();
        }
      }
      return { starts };
    }
    const { browser, page, errors } = await launch({ args: GPU_ARGS });
    try {
      const interactiveMs = round(await interactive(page, base, file, "1:1"));
      const gpu = await renderer(page);
      assert.doesNotMatch(gpu, /swiftshader|llvmpipe|no WebGL/i);
      await page.keyboard.press("Shift+0");
      await page.waitForTimeout(400);
      assert.equal(await page.locator(".topbar__zoom").textContent(), "100%");
      const review = page.locator(".topbar__pill", { hasText: /^2 suggestions? to review$/ });
      if (cameraPhase === "pending") {
        await review.waitFor();
        await page.locator(".cv-ai[data-kind='changed']").first().waitFor();
      }
      const summary = (frames) => ({ medianMs: round(percentile(frames, 50)), p99Ms: round(percentile(frames, 99)) });
      const pan = summary(await motion(page, 120, { dx: 12 }));
      const zoom = summary(await motion(page, 120, { zoom: 8 }));
      const memory = await heap(page);
      if (cameraPhase) {
        const camera = await cameraCost(page);
        assert.deepEqual(errors, []);
        return { gpu, interactiveMs, pan, zoom, memory, camera };
      }
      // The two outstanding edits now overlap accepted work. Measure the real review
      // controls and canvas after the selected preview, independently of server latency.
      const selected = page.locator(".rv-run[data-reviewing]");
      await review.waitFor();
      const start = performance.now();
      await review.click();
      const rows = selected.locator(".rv-layer");
      await rows.first().waitFor();
      await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
      const preview = {
        openMs: round(performance.now() - start),
        change: await selected.getAttribute("aria-label"),
        rows: await rows.count(),
        memory: await heap(page),
      };
      assert.deepEqual(errors, []);
      return { gpu, interactiveMs, pan, zoom, memory, preview };
    } finally {
      await browser.close();
    }
  } finally {
    await web.close();
  }
}
