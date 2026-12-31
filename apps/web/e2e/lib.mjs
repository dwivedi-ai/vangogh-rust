// Shared helpers for the editor smoke script (Playwright, Chromium from the local cache).
import { chromium } from "playwright-core";
import { existsSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

export const BASE = process.env.VANGOGH_WEB_URL ?? "http://localhost:5173";

function findChromium() {
  if (process.env.CHROMIUM_PATH) return process.env.CHROMIUM_PATH;
  const pinned = chromium.executablePath();
  if (existsSync(pinned)) return pinned;
  const cache = join(homedir(), ".cache", "ms-playwright");
  const dirs = existsSync(cache) ? readdirSync(cache).filter((d) => d.startsWith("chromium-")).sort().reverse() : [];
  for (const d of dirs) {
    const p = join(cache, d, "chrome-linux64", "chrome");
    if (existsSync(p)) return p;
  }
  throw new Error("No cached Chromium found; set CHROMIUM_PATH");
}

/**
 * Runs in every page before the app: a check can hold back the app's timers of one length, or make
 * its clock crawl. Without that, anything the app gives a time (3 s to undo an answer, 250 ms before
 * a press pans, 400 ms for a double press) is a race between the test and a busy machine.
 */
function pageTime() {
  const { setTimeout: set, clearTimeout: clear } = window;
  const held = new Map(); // length → (timer id → what it runs)
  window.setTimeout = (run, ms, ...args) => {
    const waiting = held.get(ms);
    if (!waiting || typeof run !== "function") return set(run, ms, ...args);
    const id = set(() => {}, 0);
    waiting.set(id, () => run(...args));
    return id;
  };
  window.clearTimeout = (id) => {
    for (const waiting of held.values()) waiting.delete(id);
    clear(id);
  };
  const date = Date.now.bind(Date);
  const clock = performance.now.bind(performance);
  let from = null;
  const shown = (now, start) => (from ? start + (now - start) / 100 : now);
  Date.now = () => Math.round(shown(date(), from?.date));
  performance.now = () => shown(clock(), from?.clock);
  window.__e2eTime = {
    hold: (ms) => void (held.has(ms) || held.set(ms, new Map())),
    release: (ms) => {
      const waiting = held.get(ms);
      held.delete(ms);
      for (const run of waiting?.values() ?? []) run();
    },
    crawl: (on) => void (from = on ? { date: date(), clock: clock() } : null),
  };
}

export async function launch({ args = [], demo = false } = {}) {
  if (demo) {
    const response = await fetch(BASE + "/api/ai/status");
    if (!response.ok || (await response.json()).provider !== "demo") {
      throw new Error("This suite sends scripted prompts. Start the disposable test server with --ai-demo.");
    }
  }
  // Shared memory in /dev/shm, as a user's Chrome keeps it: Playwright's default
  // --disable-dev-shm-usage (for containers with a 64 MB /dev/shm) moves it to /tmp, where every
  // response's 2 MiB data pipe counts against the user's /tmp quota; near the quota Chrome fails
  // loads with ERR_INSUFFICIENT_RESOURCES or its renderer crashes.
  const browser = await chromium.launch({ executablePath: findChromium(), headless: true, args, ignoreDefaultArgs: ["--disable-dev-shm-usage"] });
  const context = await browser.newContext({ viewport: { width: 1600, height: 900 }, deviceScaleFactor: 1 });
  await context.addInitScript(pageTime);
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  // A failed request's console error doesn't name its URL; this does (navigation aborts are normal and skipped).
  page.on("requestfailed", (r) => {
    const why = r.failure()?.errorText ?? "";
    if (!why.includes("ERR_ABORTED")) console.error(`request failed: ${why} ${r.method()} ${r.url()}`);
  });
  // Likewise an HTTP error's console line has no URL: log it (diagnostic only; the console check still decides).
  page.on("response", (r) => { if (r.status() >= 400) console.error(`HTTP ${r.status()} ${r.request().method()} ${r.url()}`); });
  return { browser, page, errors };
}

/** Open a fixture client when the server has joined it. Each command resolves on its own ack. */
export async function syncCommands(fileId, page) {
  const ws = new WebSocket(`${BASE.replace(/^http/, "ws")}/api/files/${fileId}/sync`);
  // A failed assertion can skip explicit cleanup and leave Node waiting on the socket.
  const close = () => ws.close();
  page.once("close", close);
  const welcome = Promise.withResolvers();
  const pending = new Map();
  let seq = 0;
  const closed = () => {
    page.off("close", close);
    const err = new Error(`Fixture sync closed for file ${fileId}`);
    welcome.reject(err);
    for (const result of pending.values()) result.reject(err);
    pending.clear();
  };
  ws.onclose = closed;
  ws.onerror = closed;
  ws.onmessage = ({ data }) => {
    const msg = JSON.parse(data);
    if (msg.type === "welcome") return welcome.resolve(msg.sessionId);
    const result = pending.get(msg.clientSeq);
    if (!result || (msg.type !== "ack" && msg.type !== "reject")) return;
    pending.delete(msg.clientSeq);
    if (msg.type === "ack") result.resolve(msg);
    else result.reject(new Error(msg.error.message));
  };
  const opening = setTimeout(() => ws.close(), 30_000);
  const session = await welcome.promise.finally(() => clearTimeout(opening));
  const exec = async (command, args) => {
    if (ws.readyState !== WebSocket.OPEN) throw new Error("Fixture sync is closed");
    const clientSeq = ++seq;
    const result = Promise.withResolvers();
    pending.set(clientSeq, result);
    const timer = setTimeout(() => result.reject(new Error(`Timed out waiting for ${command}`)), 30_000);
    try {
      ws.send(JSON.stringify({ type: "exec", clientSeq, command, args }));
      return await result.promise;
    } finally {
      pending.delete(clientSeq);
      clearTimeout(timer);
    }
  };
  return { ws, session, exec, close };
}

/**
 * How long a check waits before it says something never came: at least half a minute. It only ends a
 * hang, so a slow machine doesn't fail a check; what is there already is seen at once.
 */
const patience = (ms) => Math.max(ms, 30_000);

/** Assertion + document helpers bound to a page and the open file. */
export function helpers(page, getFileId) {
  // A separate editing session for each fixture command keeps setup out of the UI undo stack.
  const exec = async (command, args) => {
    const client = await syncCommands(getFileId(), page);
    try {
      return await client.exec(command, args);
    } finally {
      client.close();
    }
  };
  let step = 0;
  const check = (cond, msg) => {
    if (!cond) throw new Error(`✗ ${msg}`);
    console.log(`✓ ${msg}`);
  };
  const doc = async () => (await (await page.request.get(`${BASE}/api/files/${getFileId()}/document`)).json()).nodes;
  /**
   * Wait until the server's document satisfies `pred` (commands are async round trips), then until
   * the page has the answer too: a press right after this must not meet the page's old document.
   * (Not for long: a check can hold an answer back, or take the page offline.)
   */
  const until = async (pred, msg, timeout = 0) => {
    const start = Date.now();
    for (;;) {
      const nodes = await doc();
      if (pred(nodes)) {
        await page.locator('.sync-status[aria-busy="true"]').first().waitFor({ state: "detached", timeout: 2000 }).catch(() => {});
        check(true, msg);
        return nodes;
      }
      if (Date.now() - start > patience(timeout)) check(false, msg);
      await page.waitForTimeout(100);
    }
  };
  /** Wait until `fn()` — any page-side check (DOM, layout, focus) — returns something truthy. */
  const poll = async (fn, msg, timeout = 0) => {
    const start = Date.now();
    for (;;) {
      const v = await fn();
      if (v) {
        check(true, msg);
        return v;
      }
      if (Date.now() - start > patience(timeout)) check(false, msg);
      await page.waitForTimeout(50);
    }
  };
  /**
   * Where layer `id` is drawn, in page pixels (its rotated bounds with previews applied): the app's
   * test hook (`editor/testHooks.ts`). Waits for this page's changes to come back from the server
   * first: sizes the server derives (auto-width text) arrive with them. Then waits for the layer
   * to be drawn.
   */
  const boxOf = async (id, timeout = 0) => {
    await page.locator('.sync-status[aria-busy="false"]').waitFor({ timeout: patience(timeout) });
    const start = Date.now();
    for (;;) {
      const b = await page.evaluate((nodeId) => window.__vangoghTest?.screenRect(nodeId) ?? null, id);
      if (b) return b;
      if (Date.now() - start > patience(timeout)) throw new Error(`no box for ${id}`);
      await page.waitForTimeout(50);
    }
  };
  /** Whether layer `id` is drawn now (on the page shown, visible, not deleted). */
  const drawn = (id) => page.evaluate((nodeId) => !!window.__vangoghTest?.screenRect(nodeId), id);
  /** The colour the canvas shows at client point (x, y): [r, g, b] 0–255 (null before the engine draws). */
  const colorAt = (x, y) =>
    page.evaluate(([px, py]) => {
      const p = window.__vangoghTest?.pixels(px, py, 1, 1);
      return p ? p.data.slice(0, 3) : null;
    }, [x, y]);
  /** Where text layer `id`'s first baseline starts, in client px (the engine's text layout). */
  const textBaseline = (id) => page.evaluate((nodeId) => window.__vangoghTest?.textBaseline(nodeId) ?? null, id);
  /** The first line's baseline of the HTML text in `selector` (the in-place editor), client y. */
  const domBaseline = (selector) =>
    page.evaluate((sel) => {
      const el = document.querySelector(sel);
      const first = el && document.createTreeWalker(el, NodeFilter.SHOW_TEXT).nextNode();
      if (!first) return null;
      const m = document.createElement("span");
      m.style.cssText = "display:inline-block;width:0;height:0;vertical-align:baseline";
      first.parentNode.insertBefore(m, first);
      const y = m.getBoundingClientRect().top;
      m.remove();
      return y;
    }, selector);
  /** The view: { zoom, panX, panY }. */
  const viewport = () => page.evaluate(() => window.__vangoghTest.viewport());
  /**
   * Hold back the page's timers of `ms` until the function this returns is called: what still waits
   * then runs. For looking into a window the app closes by itself.
   */
  const holdTimers = async (ms) => {
    await page.evaluate((ms) => window.__e2eTime.hold(ms), ms);
    return () => page.evaluate((ms) => window.__e2eTime.release(ms), ms);
  };
  /** Do `presses` with the page's clock all but stopped: they count as quick, however long they take. */
  const atOnce = async (presses) => {
    await page.evaluate(() => window.__e2eTime.crawl(true));
    try {
      await presses();
    } finally {
      await page.evaluate(() => window.__e2eTime.crawl(false));
    }
  };
  /** Press a hold-to-confirm button once it has armed, and keep pressing until it confirms (HoldButton.tsx). */
  const holdToConfirm = async (button, via = "pointer") => {
    const el = await button.elementHandle();
    await page.waitForFunction((b) => b.dataset.state === "armed", el);
    if (via === "keyboard") await button.focus();
    else await button.hover();
    await (via === "keyboard" ? page.keyboard.down("Enter") : page.mouse.down());
    await page.waitForFunction((b) => !b.isConnected || b.dataset.state === "done", el);
    await (via === "keyboard" ? page.keyboard.up("Enter") : page.mouse.up());
  };
  const drag = async (from, to, opts = {}) => {
    // A press that rests 250 ms on empty canvas pans instead (holdToPan.ts): this one doesn't rest.
    const letGo = await holdTimers(250);
    await page.mouse.move(from.x, from.y);
    await page.mouse.down({ button: opts.button ?? "left" });
    await page.mouse.move((from.x + to.x) / 2, (from.y + to.y) / 2, { steps: 4 });
    await page.mouse.move(to.x, to.y, { steps: 4 });
    await page.mouse.up({ button: opts.button ?? "left" });
    await letGo();
  };
  /** Wait until the page has rendered what just changed in it (a key's zoom, a click's state): two frames. */
  const frames = () => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  /** Wait for rendering and for the finite CSS animations running (dialogs, popovers) to end. */
  const still = async () => {
    await frames();
    await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getComputedTiming().iterations === Infinity));
  };
  /**
   * Wait until every change this page sent has its answer (the save status isn't busy): the barrier
   * before checking that something did *not* change.
   */
  const settled = () => page.locator('.sync-status[aria-busy="false"]').waitFor();
  const progressShot = async (path) => {
    if (process.env.VANGOGH_E2E_SCREENSHOTS === "failure") return;
    await still();
    await page.screenshot({ path });
  };
  const shot = (out, name) => progressShot(`${out}/int-${name}.png`);
  /** Ids of the layers selected in the layer tree. */
  const selectedIds = () => page.locator(".layer-row[data-selected]").evaluateAll((els) => els.map((e) => e.getAttribute("data-id")).sort());
  return { check, exec, doc, until, poll, frames, still, settled, boxOf, drawn, colorAt, textBaseline, domBaseline, viewport, drag, holdTimers, atOnce, holdToConfirm, shot, progressShot, selectedIds, nextStep: () => String(++step).padStart(2, "0") };
}

export const byKind = (nodes, kind) => Object.values(nodes).filter((n) => n.kind === kind);
export const center = (b) => ({ x: b.x + b.width / 2, y: b.y + b.height / 2 });

export const hex = (c) => "#" + [c.r, c.g, c.b].map((v) => Math.round(v * 255).toString(16).padStart(2, "0")).join("").toUpperCase();
