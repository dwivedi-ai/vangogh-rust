// Shared by the checked-in 100k GPU budgets and the optional design-thread measurements.

/** Real GPU in headless Chrome (docs/PHASE5_GATE.md §6), not SwiftShader. */
export const GPU_ARGS = ["--use-angle=gl", "--ignore-gpu-blocklist", "--enable-gpu"];

export const percentile = (xs, p) => {
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.floor((p / 100) * s.length))];
};
export const round = (v) => Math.round(v * 100) / 100;

/** Open a file and wait until it's interactive: the document loaded and drawn by the engine. Returns ms from navigation. */
export async function interactive(page, base, id, probe) {
  await page.goto(`${base}/files/${id}`);
  return page.evaluate(
    (probe) =>
      new Promise((resolve, reject) => {
        const tick = () => {
          if (document.querySelector(".canvas__skia") && window.__vangoghTest?.screenRect(probe)) requestAnimationFrame(() => resolve(performance.now()));
          else if (performance.now() > 60_000) reject(new Error(`the file never became interactive: canvas ${document.querySelector(".canvas__skia") ? "mounted" : "missing"}, layer ${probe} ${window.__vangoghTest ? "not drawn" : "no test hook"} (is the engine in the build?)`));
          else requestAnimationFrame(tick);
        };
        tick();
      }),
    probe,
  );
}

/** Frame intervals (ms) while the view moves `frames` times: wheel pans (`dx`) or ⌘-wheel zooms (`zoom`). */
export function motion(page, frames, { dx = 0, zoom = 0 }) {
  return page.evaluate(
    async ({ frames, dx, zoom }) => {
      const el = document.querySelector("[data-canvas-root]");
      const r = el.getBoundingClientRect();
      const at = { clientX: r.x + r.width / 2, clientY: r.y + r.height / 2, bubbles: true, cancelable: true };
      const out = [];
      await new Promise((f) => requestAnimationFrame(f));
      let last = performance.now();
      for (let i = 0; i < frames; i++) {
        // Back and forth, so the view stays over the page.
        const s = Math.floor(i / 30) % 2 ? -1 : 1;
        el.dispatchEvent(new WheelEvent("wheel", zoom ? { ...at, ctrlKey: true, deltaY: zoom * s } : { ...at, deltaX: dx * s }));
        await new Promise((f) => requestAnimationFrame(f));
        const now = performance.now();
        out.push(now - last);
        last = now;
      }
      return out;
    },
    { frames, dx, zoom },
  );
}

export function renderer(page) {
  return page.evaluate(() => {
    const gl = document.createElement("canvas").getContext("webgl2");
    const ext = gl?.getExtension("WEBGL_debug_renderer_info");
    return gl ? String(ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER)) : "no WebGL 2";
  });
}

export async function heap(page) {
  const cdp = await page.context().newCDPSession(page);
  try {
    await cdp.send("HeapProfiler.collectGarbage");
    const { usedSize } = await cdp.send("Runtime.getHeapUsage");
    const engine = await page.evaluate(() => window.__vangoghTest.engineMemory());
    return { jsHeap: usedSize, engine };
  } finally {
    await cdp.detach();
  }
}
