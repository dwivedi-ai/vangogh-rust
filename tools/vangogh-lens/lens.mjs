#!/usr/bin/env node
// vanGogh Lens capture driver (spikes 1–3, docs/research/codebase-to-design.md).
//
// Runs a web app in headless Chrome and writes, per route × breakpoint, one CDP
// `DOMSnapshot.captureSnapshot` (plus the few things a snapshot lacks: images' bytes, inline SVGs
// rasterized, the fonts Chrome actually used, authored sizes from the Typed OM) and a screenshot.
// `crates/vangogh-capture` turns the result into a `.vangogh` file.
//
//   node tools/vangogh-lens/lens.mjs routes  --url http://127.0.0.1:7463 [--project DIR]
//   node tools/vangogh-lens/lens.mjs capture --url http://127.0.0.1:7463 --out DIR
//        [--routes /,/blog/ | --project DIR] [--dir DIST] [--widths 1440,768,390] [--workers 5] [--shots]
//        [--stream]   (one JSON line per event on stdout, for the vanGogh server: see `emit`)
//   node tools/vangogh-lens/lens.mjs serve   --dir DIST --port 7463      (static server, SPA fallback)
//   node tools/vangogh-lens/lens.mjs pages   --dir HTML_DIR --out DIR      (capture local .html files)
//
// Output (DIR): manifest.json, captures/<slug>@<width>.json, shots/<slug>@<width>.png,
// blobs/<sha256>, fonts/<file> (+ manifest.fonts: family/weight/style → file).

import { createRequire } from "node:module";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir } from "node:os";
import { dirname, extname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "..", "..");
// playwright-core comes from the web app's dev dependencies (no new lockfile entries).
const { chromium } = createRequire(join(repo, "apps", "web", "package.json"))("playwright-core");

// ---------------------------------------------------------------------------------------------
// CLI

function parseArgs(argv) {
  const out = { _: [] };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a.startsWith("--no-")) out[a.slice(5)] = false;
    else if (a.startsWith("--")) out[a.slice(2)] = argv[i + 1]?.startsWith("--") || argv[i + 1] === undefined ? true : argv[++i];
    else out._.push(a);
  }
  return out;
}

const now = () => performance.now();

// `--stream`: one JSON line per event on stdout, in the order they happen —
//   { event: "browser", revision, version, path, sandbox, lastKnownGood }   the capture browser
//   { event: "routes", routes, unresolved? }                 the routes it will capture
//   { event: "capture", route, width, file, fonts }          one screen captured (`file` in the out
//                                                            folder; `fonts`: font files new with it)
//   { event: "routeFailed", route, error }
//   { event: "note", route, text }                           something the run's details should say
//   { event: "done", timings, fonts }
// Logs go to stderr.
function emit(opts, e) {
  if (opts.stream) process.stdout.write(JSON.stringify(e) + "\n");
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const cmd = args._[0];
  if (cmd === "serve") {
    const srv = await serveDir(resolve(args.dir), Number(args.port ?? 7463));
    console.log(`serving ${args.dir} on ${srv.url}`);
    return;
  }
  if (cmd === "routes") {
    const t0 = now();
    const browser = await launch();
    const found = await discoverRoutes(browser, args.url, args.project && resolve(args.project));
    await browser.close();
    console.log(JSON.stringify({ ...found, ms: Math.round(now() - t0) }, null, 2));
    return;
  }
  if (cmd === "capture" || cmd === "pages") {
    const t0 = now();
    const out = resolve(args.out ?? "lens-out");
    const widths = String(args.widths ?? "1440,768,390").split(",").map(Number);
    const workers = Number(args.workers ?? 5);
    const browser = await launch();
    emit({ stream: args.stream === true }, { event: "browser", ...browserInfo });
    let base = args.url;
    let server = null;
    let routes;
    let discovery = null;
    if (cmd === "capture" && args.dir) {
      // A built site: serve it (SPA fallback when there's no 404.html).
      server = await serveDir(resolve(args.dir), Number(args.port ?? 0));
      base = server.url;
    }
    const opts = {
      workers,
      shots: args.shots === true || args.shots === "true",
      settle: Number(args.settle ?? 0),
      stream: args.stream === true,
    };
    const fonts = fontDownloader(join(out, "fonts"));
    let first = null;
    if (cmd === "pages") {
      server = await serveDir(resolve(args.dir), Number(args.port ?? 0));
      base = server.url;
      routes = readdirSync(resolve(args.dir)).filter((f) => f.endsWith(".html")).sort().map((f) => "/" + f);
    } else if (args.routes) {
      routes = String(args.routes).split(",");
    } else {
      // The first screen (`/` at the first width) comes first (§6): the routes are found once it
      // is captured (finding them loads pages too, which slowed a dev server's first page).
      let firstCaptured;
      const captured = new Promise((ok) => (firstCaptured = ok));
      first = captureAll(browser, base, ["/"], widths, out, { ...opts, workers: 1, fonts, onCapture: firstCaptured });
      await Promise.race([captured, first]);
      discovery = await discoverRoutes(browser, base, args.project && resolve(args.project));
      routes = discovery.routes.filter((r) => r !== "/");
      emit(opts, { event: "routes", routes: ["/", ...routes], unresolved: discovery.unresolved });
    }
    if (routes && !first) emit(opts, { event: "routes", routes });
    const tDiscovered = now();
    const rest = await captureAll(browser, base, routes, widths, out, { ...opts, fonts });
    const home = first ? await first : null;
    const res = home
      ? {
          routes: [...home.routes, ...rest.routes],
          firstCaptureMs: home.firstCaptureMs ?? rest.firstCaptureMs,
        }
      : rest;
    res.fonts = await fonts.all();
    await browser.close();
    server?.close();
    const manifest = {
      tool: "vangogh-lens/0",
      browser: browserInfo,
      base,
      widths,
      workers,
      discovery,
      routes: res.routes,
      fonts: res.fonts,
      timings: {
        discoverMs: Math.round(tDiscovered - t0),
        captureMs: Math.round(now() - tDiscovered),
        totalMs: Math.round(now() - t0),
        firstCaptureMs: res.firstCaptureMs != null ? Math.round(res.firstCaptureMs - t0) : null,
      },
    };
    writeFileSync(join(out, "manifest.json"), JSON.stringify(manifest, null, 2));
    if (opts.stream) {
      emit(opts, { event: "done", timings: manifest.timings, fonts: res.fonts.length });
      return;
    }
    console.log(
      `captured ${res.routes.length} routes × ${widths.length} widths in ${manifest.timings.totalMs} ms ` +
        `(discovery ${manifest.timings.discoverMs} ms, first capture at ${manifest.timings.firstCaptureMs} ms) → ${out}`,
    );
    const failed = res.routes.filter((r) => r.error);
    for (const f of failed) console.error(`✗ ${f.route}: ${f.error}`);
    return;
  }
  console.error("usage: lens.mjs routes|capture|pages|serve … (see the header of this file)");
  process.exit(2);
}

// ---------------------------------------------------------------------------------------------
// Chrome

// The capture browser: the newest Chromium in Playwright's cache (or CHROMIUM_PATH). Text geometry
// and pixels depend on its version, so captures record it (manifest `browser`, the `browser`
// stream event), and LAST_KNOWN_GOOD names the one every Lens measurement so far was made with
// (Chrome for Testing 147.0.7727.15); a run with another one says so in its details.
export const LAST_KNOWN_GOOD = { revision: "1217", version: "147.0.7727.15" };

// Playwright's browser cache on this system (PLAYWRIGHT_BROWSERS_PATH, else the per-OS default).
function playwrightCache(platform = process.platform, env = process.env, home = homedir()) {
  if (env.PLAYWRIGHT_BROWSERS_PATH && env.PLAYWRIGHT_BROWSERS_PATH !== "0") return env.PLAYWRIGHT_BROWSERS_PATH;
  if (platform === "darwin") return join(home, "Library", "Caches", "ms-playwright");
  if (platform === "win32") return join(env.LOCALAPPDATA ?? join(home, "AppData", "Local"), "ms-playwright");
  return join(home, ".cache", "ms-playwright");
}

// Where a `chromium-<rev>` folder keeps its executable, per OS (newest layout first).
function cachedExecutables(platform = process.platform) {
  if (platform === "darwin") {
    const testing = "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing";
    return [`chrome-mac-arm64/${testing}`, `chrome-mac/${testing}`, "chrome-mac/Chromium.app/Contents/MacOS/Chromium"];
  }
  if (platform === "win32") return ["chrome-win64/chrome.exe", "chrome-win/chrome.exe"];
  return ["chrome-linux64/chrome", "chrome-linux/chrome"];
}

// A local dev server's own certificate (https://localhost with a self-signed certificate) is
// accepted; any other site's certificate is checked as usual.
export const contextTls = (base) => {
  const u = new URL(base);
  const host = u.hostname.replace(/^\[|\]$/g, "");
  const local = host === "localhost" || host.endsWith(".localhost") || /^127\./.test(host) || host === "::1";
  return u.protocol === "https:" && local ? { ignoreHTTPSErrors: true } : {};
};

// Chrome, Chromium or Edge installed on the system: the fallback when Playwright's own build isn't.
export function installedBrowsers(platform = process.platform, env = process.env) {
  if (platform === "darwin") {
    return ["Google Chrome", "Chromium", "Microsoft Edge"].map((app) => `/Applications/${app}.app/Contents/MacOS/${app}`);
  }
  if (platform === "win32") {
    const roots = [env.PROGRAMFILES, env["PROGRAMFILES(X86)"], env.LOCALAPPDATA].filter(Boolean);
    return roots.flatMap((r) => [join(r, "Google", "Chrome", "Application", "chrome.exe"), join(r, "Microsoft", "Edge", "Application", "msedge.exe")]);
  }
  const names = ["google-chrome-stable", "google-chrome", "chromium", "chromium-browser", "microsoft-edge-stable", "microsoft-edge"];
  return ["/usr/bin", "/usr/local/bin", "/snap/bin"].flatMap((d) => names.map((n) => join(d, n)));
}

function findChromium() {
  if (process.env.CHROMIUM_PATH) return { path: process.env.CHROMIUM_PATH, revision: null };
  const pinned = chromium.executablePath();
  if (existsSync(pinned)) return { path: pinned, revision: pinned.match(/chromium-(\d+)/)?.[1] ?? null };
  const cache = playwrightCache();
  const dirs = existsSync(cache) ? readdirSync(cache).filter((d) => /^chromium-\d+$/.test(d)).sort((a, b) => b.split("-")[1] - a.split("-")[1]) : [];
  for (const d of dirs) {
    for (const exe of cachedExecutables()) {
      const p = join(cache, d, exe);
      if (existsSync(p)) return { path: p, revision: d.split("-")[1] };
    }
  }
  // An installed browser works too; its version (not a Playwright revision) is recorded with the capture.
  const installed = installedBrowsers().find((p) => existsSync(p));
  if (installed) return { path: installed, revision: null };
  throw new Error("No Chrome or Chromium found: install Google Chrome, run `npx playwright install chromium`, or set CHROMIUM_PATH");
}

let browserInfo = null;

async function launch() {
  const chrome = findChromium();
  // Isolated capture hosts may explicitly allow an unsandboxed browser.
  const options = (sandbox) => ({
    executablePath: chrome.path,
    headless: true,
    chromiumSandbox: sandbox,
    ignoreDefaultArgs: ["--disable-dev-shm-usage"],
    // Text drawn like vanGogh's Skia: no hinting, greyscale anti-aliasing, sRGB output.
    args: (process.env.LENS_CHROME_ARGS ?? "--font-render-hinting=none --disable-lcd-text --hide-scrollbars --force-color-profile=srgb")
      .split(" ")
      .filter(Boolean),
  });
  let sandbox = true;
  let browser;
  try {
    if (process.env.LENS_SIMULATE_NO_SANDBOX === "1") throw new Error("[err] No usable sandbox! (simulated: LENS_SIMULATE_NO_SANDBOX)");
    browser = await chromium.launch(options(true));
  } catch (e) {
    if (!/No usable sandbox|SUID sandbox/i.test(String(e?.message ?? e))) throw e;
    if (process.env.LENS_ALLOW_NO_SANDBOX !== "1") {
      throw new Error("Chrome requires a working sandbox to capture this project.", { cause: e });
    }
    process.stderr.write("Chrome's sandbox isn't available on this system; capturing without it\n");
    sandbox = false;
    browser = await chromium.launch(options(false));
  }
  browserInfo = {
    revision: chrome.revision,
    version: browser.version(),
    path: chrome.path,
    sandbox,
    lastKnownGood: LAST_KNOWN_GOOD,
  };
  return browser;
}

// ---------------------------------------------------------------------------------------------
// Static server (built sites: Astro/Vite dist). Directory → index.html; unknown paths → 404.html,
// or index.html for SPAs (`--spa`).

const TYPES = {
  ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css",
  ".svg": "image/svg+xml", ".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg", ".webp": "image/webp",
  ".gif": "image/gif", ".avif": "image/avif", ".woff2": "font/woff2", ".woff": "font/woff", ".ttf": "font/ttf",
  ".json": "application/json", ".xml": "application/xml", ".txt": "text/plain", ".ico": "image/x-icon",
};

export function serveDir(root, port = 0, { spa = existsSync(join(root, "index.html")) && !existsSync(join(root, "404.html")) } = {}) {
  return new Promise((ok) => {
    const server = createServer((req, res) => {
      let p;
      try {
        p = decodeURIComponent(new URL(req.url, "http://x").pathname);
      } catch {
        // A malformed escape (`/100%`) is the request's problem, not the server's.
        res.writeHead(400).end("bad request");
        return;
      }
      let file = join(root, p);
      if (!file.startsWith(root)) {
        res.writeHead(403).end();
        return;
      }
      if (existsSync(file) && statSync(file).isDirectory()) file = join(file, "index.html");
      else if (!existsSync(file) && existsSync(file + ".html")) file = file + ".html";
      let status = 200;
      if (!existsSync(file)) {
        if (spa && !extname(p)) file = join(root, "index.html");
        else {
          status = 404;
          file = join(root, "404.html");
          if (!existsSync(file)) {
            res.writeHead(404).end("not found");
            return;
          }
        }
      }
      res.writeHead(status, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" });
      res.end(readFileSync(file));
    });
    server.listen(port, "127.0.0.1", () => {
      const url = `http://127.0.0.1:${server.address().port}`;
      ok({ url, close: () => server.close() });
    });
  });
}

// ---------------------------------------------------------------------------------------------
// Route discovery (spike 3): static scan of the project (file routes, router configs), the
// sitemap, and a same-origin link crawl in the browser (SPAs render their links). Dynamic routes
// (`[slug]`, `:id`) are filled from crawled/sitemap URLs that match them.

function walk(dir, out = []) {
  if (!existsSync(dir)) return out;
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (e.name === "node_modules" || e.name.startsWith(".")) continue;
    const p = join(dir, e.name);
    if (e.isDirectory()) walk(p, out);
    else out.push(p);
  }
  return out;
}

function staticRoutes(project) {
  const patterns = new Set();
  const sources = [];
  // Astro / Next pages-router style file routes.
  for (const pagesDir of ["src/pages", "pages", "app", "src/app"].map((d) => join(project, d))) {
    for (const f of walk(pagesDir)) {
      const rel = relative(pagesDir, f).replaceAll("\\", "/");
      const isAppRouter = pagesDir.endsWith("app");
      if (isAppRouter && !/\/?page\.(tsx|jsx|ts|js|mdx)$/.test(rel)) continue;
      if (!isAppRouter && !/\.(astro|md|mdx|tsx|jsx|svelte|vue|html)$/.test(rel)) continue; // .ts endpoints aren't pages
      if (/(^|\/)_/.test(rel) && !isAppRouter) continue;
      let r = "/" + rel.replace(/(^|\/)page\.\w+$/, "").replace(/\.\w+$/, "").replace(/(^|\/)index$/, "");
      r = r.replace(/\/\([^)]+\)/g, ""); // route groups
      if (r !== "/" && !r.endsWith("/")) r += "/";
      patterns.add(r.replace(/\/+/g, "/"));
      sources.push(rel);
    }
  }
  // A plain static site (no framework): every .html file is a page.
  if (!existsSync(join(project, "package.json"))) {
    for (const f of walk(project).filter((f) => f.endsWith(".html"))) {
      const rel = relative(project, f).replaceAll("\\", "/");
      let r = "/" + rel.replace(/(^|\/)index\.html$/, "$1");
      if (rel === "404.html") r = "/404/";
      patterns.add(r);
      sources.push(rel);
    }
  }
  // React Router / Vue Router configs: `path: "…"` and `<Route path="…">`.
  for (const f of walk(join(project, "src")).filter((f) => /\.(t|j)sx?$|\.vue$/.test(f))) {
    const text = readFileSync(f, "utf8");
    if (!/createBrowserRouter|createHashRouter|<Route\b|RouterProvider|createRouter|routes\s*[:=]/.test(text)) continue;
    const re = /(?:\bpath\s*:\s*|<Route[^>]*\bpath=)["'`]([^"'`]*)["'`]/g;
    let m;
    const nested = [];
    while ((m = re.exec(text))) nested.push(m[1]);
    if (nested.length) sources.push(relative(project, f));
    for (const p of nested) patterns.add(p.startsWith("/") ? p : "/" + p);
  }
  return { patterns: [...patterns], sources };
}

function patternRegex(p) {
  // /blog/[...slug]/ → ^/blog/.+/?$ ; /users/:id → ^/users/[^/]+/?$
  const body = p
    .replace(/\/$/, "")
    .split("/")
    .map((seg) => {
      if (/^\[\.\.\..+\]$/.test(seg)) return ".+";
      if (/^\[.+\]$/.test(seg) || seg.startsWith(":")) return "[^/]+";
      if (seg === "*") return ".*";
      return seg.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    })
    .join("/");
  return new RegExp(`^${body || ""}/?$`);
}

const isDynamic = (p) => /\[|:|\*/.test(p);

async function sitemapUrls(base) {
  const urls = [];
  const fetchText = async (u) => {
    try {
      const r = await fetch(u);
      return r.ok ? await r.text() : null;
    } catch {
      return null;
    }
  };
  for (const name of ["/sitemap-index.xml", "/sitemap.xml"]) {
    const text = await fetchText(new URL(name, base));
    if (!text) continue;
    const locs = [...text.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1].trim());
    for (const loc of locs) {
      if (loc.endsWith(".xml")) {
        const sub = await fetchText(new URL(new URL(loc).pathname, base));
        if (sub) urls.push(...[...sub.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1].trim()));
      } else urls.push(loc);
    }
    break;
  }
  return urls.map((u) => new URL(u).pathname);
}

// Visit pages breadth-first from `seeds`, following same-origin links (rendered by the app, so
// SPAs work). Returns path → { status, text } (a fingerprint of the rendered text).
async function crawl(browser, base, seeds, limit = 400) {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, ...contextTls(base) });
  const origin = new URL(base).origin;
  const seen = new Set(seeds);
  const queue = [...seeds];
  const found = new Map();
  const run = async () => {
    const page = await ctx.newPage();
    while (queue.length && found.size < limit) {
      const path = queue.shift();
      try {
        const resp = await page.goto(origin + path, { waitUntil: "load", timeout: 15000 });
        await page.waitForTimeout(80);
        const text = await page.evaluate(() => (document.body?.innerText ?? "").replace(/\s+/g, " ").trim());
        found.set(path, { status: resp?.status() ?? 0, text });
        if (!resp || resp.status() >= 400) continue;
        const links = await page.$$eval("a[href]", (as) => as.map((a) => a.href));
        for (const l of links) {
          let u;
          try {
            u = new URL(l);
          } catch {
            continue;
          }
          if (u.origin !== origin) continue;
          if (/\.(xml|txt|png|jpe?g|svg|webp|pdf|json|ico|css|js)$/i.test(u.pathname)) continue;
          if (!seen.has(u.pathname)) {
            seen.add(u.pathname);
            queue.push(u.pathname);
          }
        }
      } catch {
        /* unreachable route: skipped */
      }
    }
    await page.close();
  };
  await Promise.all(Array.from({ length: 4 }, run));
  await ctx.close();
  return found;
}

// The same crawl over plain HTTP, for server-rendered sites (their HTML already has the links):
// milliseconds per page instead of a browser load.
async function httpCrawl(base, seeds, limit = 400) {
  const origin = new URL(base).origin;
  const seen = new Set(seeds);
  const queue = [...seeds];
  const found = new Map();
  const run = async () => {
    while (queue.length && found.size < limit) {
      const path = queue.shift();
      try {
        const r = await fetch(origin + path);
        const html = await r.text();
        const text = html
          .replace(/<(script|style)[\s\S]*?<\/\1>/gi, " ")
          .replace(/<[^>]+>/g, " ")
          .replace(/\s+/g, " ")
          .trim();
        found.set(path, { status: r.status, text });
        if (r.status >= 400) continue;
        for (const m of html.matchAll(/<a\b[^>]*\bhref\s*=\s*["']([^"'#]+)/gi)) {
          let u;
          try {
            u = new URL(m[1], origin + path);
          } catch {
            continue;
          }
          if (u.origin !== origin) continue;
          if (/\.(xml|txt|png|jpe?g|svg|webp|pdf|json|ico|css|js)$/i.test(u.pathname)) continue;
          if (!seen.has(u.pathname)) {
            seen.add(u.pathname);
            queue.push(u.pathname);
          }
        }
      } catch {
        /* unreachable */
      }
    }
  };
  await Promise.all(Array.from({ length: 8 }, run));
  return found;
}

/// Whether the server's HTML for "/" is the page itself (links in it) rather than an app shell.
async function serverRendered(base) {
  try {
    const html = await (await fetch(new URL("/", base))).text();
    const links = (html.match(/<a\b[^>]*\bhref=/gi) ?? []).length;
    return links >= 2;
  } catch {
    return false;
  }
}

export async function discoverRoutes(browser, base, project) {
  const t0 = now();
  const st = project ? staticRoutes(project) : { patterns: [], sources: [] };
  const tStatic = now();
  const sitemap = await sitemapUrls(base);
  const tSitemap = now();
  // A path no app has: what "not found" looks like here (SPAs answer 200 with their 404 view).
  const probe = "/__vangogh_lens_not_found__/";
  const fixed = st.patterns.filter((p) => !isDynamic(p));
  const ssr = await serverRendered(base);
  const seeds = ["/", probe, ...fixed, ...sitemap];
  const visited = ssr ? await httpCrawl(base, seeds) : await crawl(browser, base, seeds);
  const tCrawl = now();
  const notFound = visited.get(probe)?.text;
  const norm = (p) => (p === "/" || p.endsWith("/") || extname(p) ? p : p + "/");
  const concrete = new Map(); // normalized → as served
  const notFoundPages = [];
  for (const [p, v] of visited) {
    if (p === probe) continue;
    // The app's own 404 page (a file route named 404) is a screen too.
    const is404Route = /(^|\/)404\/?$/.test(p) && fixed.includes(norm(p));
    if (v.status >= 400 && !is404Route) continue;
    if (!is404Route && p !== "/" && notFound && v.text === notFound) {
      notFoundPages.push(p);
      continue;
    }
    const k = norm(p);
    if (!concrete.has(k)) concrete.set(k, p);
  }
  // Dynamic patterns with no concrete URL are reported as unresolved.
  const dynamic = st.patterns.filter(isDynamic);
  const unresolved = dynamic.filter((d) => ![...concrete.keys()].some((c) => patternRegex(d).test(c)));
  const routes = [...concrete.values()].sort();
  return {
    routes,
    sources: { files: st.sources, patterns: st.patterns, sitemap: sitemap.length, visited: visited.size, crawl: ssr ? "http" : "browser" },
    unresolved,
    rejectedAsNotFound: notFoundPages,
    timings: {
      staticMs: Math.round(tStatic - t0),
      sitemapMs: Math.round(tSitemap - tStatic),
      crawlMs: Math.round(tCrawl - tSitemap),
    },
  };
}

// ---------------------------------------------------------------------------------------------
// Capture

const STYLES = [
  "display", "position", "visibility", "opacity", "overflow-x", "overflow-y", "z-index",
  "background-color", "background-image", "background-size", "background-position-x", "background-position-y",
  "background-repeat", "background-clip",
  "border-top-width", "border-right-width", "border-bottom-width", "border-left-width",
  "border-top-style", "border-right-style", "border-bottom-style", "border-left-style",
  "border-top-color", "border-right-color", "border-bottom-color", "border-left-color",
  "border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius",
  "box-shadow", "color", "font-family", "font-size", "font-weight", "font-style", "line-height", "letter-spacing",
  "text-align", "text-decoration-line", "text-decoration-color", "text-decoration-style", "text-transform",
  "white-space", "text-overflow", "-webkit-line-clamp", "font-variant-caps", "text-indent",
  "flex-direction", "flex-wrap", "justify-content", "align-items", "align-content", "align-self", "justify-self",
  "justify-items", "flex-grow", "flex-shrink", "flex-basis", "order",
  "row-gap", "column-gap", "padding-top", "padding-right", "padding-bottom", "padding-left",
  "margin-top", "margin-right", "margin-bottom", "margin-left",
  "width", "height", "min-width", "max-width", "min-height", "max-height", "box-sizing",
  "grid-template-columns", "grid-template-rows", "grid-column-start", "grid-column-end", "grid-row-start",
  "grid-row-end", "grid-auto-flow", "grid-auto-rows", "grid-auto-columns", "transform", "filter", "backdrop-filter", "mix-blend-mode", "object-fit",
  "object-position", "clip-path", "outline-style", "outline-width", "outline-color", "outline-offset",
  "list-style-type", "float", "vertical-align", "top", "right", "bottom", "left", "text-decoration-thickness",
  "text-underline-offset", "font-stretch", "font-variation-settings", "-webkit-text-fill-color", "content",
];

// Authored (computed, not resolved) values from the Typed OM: `auto`, `%`, `max-content`, `fr`.
const SPEC = [
  "width", "height", "flex-basis", "min-width", "max-width", "min-height", "max-height",
  "margin-top", "margin-right", "margin-bottom", "margin-left", "grid-template-columns", "grid-template-rows",
];

// Dev-only overlays a framework's dev server adds to every page (not the app's own UI): removed
// before each snapshot so they never land on screens. One list; later packages extend it.
// `error`: kept when it shows an error (the readiness check treats that as "not ready").
const DEV_OVERLAYS = [
  { selector: "astro-dev-toolbar" },
  { selector: "nextjs-portal", error: "[data-nextjs-dialog], [data-nextjs-error-overlay]" },
  { selector: "#nuxt-devtools-container, nuxt-devtools-frame" },
  { selector: "#__vue-devtools-container__, #vue-devtools-anchor" },
  { selector: "#svelte-inspector-host, sveltekit-inspector" },
  { selector: "#react-scan-root, #tanstack-router-devtools, .tsqd-parent-container" },
];

const REMOVE_DEV_OVERLAYS = (list) => {
  let n = 0;
  for (const { selector, error } of list) {
    for (const el of document.querySelectorAll(selector)) {
      const root = el.shadowRoot ?? el;
      if (error && root.querySelector(error)) continue;
      el.remove();
      n++;
    }
  }
  return n;
};

const FREEZE_CSS = `*,*::before,*::after{animation-duration:0s!important;animation-delay:0s!important;
transition:none!important;caret-color:transparent!important;scroll-behavior:auto!important}`;

// Fixed/sticky boxes in a snapshot: [{ lens, pseudo }] (`pseudo`: "::before"/"::after" of the
// tagged element `lens`, else null).
function fixedBoxes(snap) {
  const S = snap.strings;
  const d = snap.documents[0];
  const pi = STYLES.indexOf("position");
  const lensOf = (n) => {
    const a = d.nodes.attributes[n] ?? [];
    for (let k = 0; k < a.length; k += 2) if (S[a[k]] === "data-lens") return Number(S[a[k + 1]]);
    return null;
  };
  const pseudo = new Map(d.nodes.pseudoType.index.map((n, k) => [n, S[d.nodes.pseudoType.value[k]]]));
  const out = [];
  d.layout.nodeIndex.forEach((n, li) => {
    const pos = S[d.layout.styles[li][pi]];
    if (pos !== "fixed" && pos !== "sticky") return;
    const p = pseudo.get(n);
    if (p === "before" || p === "after") {
      const host = lensOf(d.nodes.parentIndex[n]);
      if (host != null) out.push({ lens: host, pseudo: `::${p}` });
    } else if (!p) {
      const l = lensOf(n);
      if (l != null) out.push({ lens: l, pseudo: null });
    }
  });
  return out;
}

// In the page: the given fixed boxes → absolute and sticky → relative, where they are now
// (scrolled to the top). Pseudo-elements get a generated rule. Returns how many were pinned.
const PIN = (list) => {
  const undo = [];
  const sheet = document.createElement("style");
  sheet.id = "__lens_pin";
  let css = "";
  let k = 0;
  const cbOffset = (el) => {
    for (let p = el.parentElement; p; p = p.parentElement) {
      const cs = getComputedStyle(p);
      if (cs.position !== "static" || cs.transform !== "none" || cs.filter !== "none" || cs.contain.includes("paint")) {
        const r = p.getBoundingClientRect();
        return [r.left + p.clientLeft, r.top + p.clientTop];
      }
    }
    return [0, 0];
  };
  for (const { lens, pseudo } of list) {
    const el = document.querySelector(`[data-lens="${lens}"]`);
    if (!el) continue;
    if (!pseudo) {
      const cs = getComputedStyle(el);
      if (cs.position !== "fixed" && cs.position !== "sticky") continue;
      undo.push([el, el.getAttribute("style")]);
      if (cs.position === "sticky") {
        el.style.setProperty("position", "relative", "important");
        for (const side of ["top", "left", "right", "bottom"]) el.style.setProperty(side, "auto", "important");
      } else {
        const r0 = el.getBoundingClientRect();
        const z = cs.zIndex === "auto" ? "0" : cs.zIndex;
        for (const [p, v] of [["position", "absolute"], ["top", "0px"], ["left", "0px"], ["right", "auto"],
          ["bottom", "auto"], ["margin", "0px"], ["width", cs.width], ["height", cs.height], ["z-index", z]])
          el.style.setProperty(p, v, "important");
        const r1 = el.getBoundingClientRect();
        el.style.setProperty("top", `${r0.top - r1.top}px`, "important");
        el.style.setProperty("left", `${r0.left - r1.left}px`, "important");
      }
      continue;
    }
    const ps = getComputedStyle(el, pseudo);
    if (ps.position !== "fixed" && ps.position !== "sticky") continue;
    const cls = `__lens_pin_${k++}`;
    el.classList.add(cls);
    undo.push([el, null, cls]);
    if (ps.position === "sticky") {
      css += `.${cls}${pseudo}{position:relative!important;top:auto!important;left:auto!important;right:auto!important;bottom:auto!important}`;
      continue;
    }
    const [ox, oy] = cbOffset(el);
    const z = ps.zIndex === "auto" ? "0" : ps.zIndex;
    css += `.${cls}${pseudo}{position:absolute!important;top:${parseFloat(ps.top) - oy}px!important;` +
      `left:${parseFloat(ps.left) - ox}px!important;right:auto!important;bottom:auto!important;` +
      `width:${ps.width}!important;height:${ps.height}!important;z-index:${z}!important}`;
  }
  sheet.textContent = css;
  document.head.appendChild(sheet);
  window.__lensUndo = undo;
  return undo.length;
};

const UNPIN = () => {
  for (const [el, style, cls] of (window.__lensUndo ?? []).reverse()) {
    if (cls) el.classList.remove(cls);
    else if (style == null) el.removeAttribute("style");
    else el.setAttribute("style", style);
  }
  document.getElementById("__lens_pin")?.remove();
  window.__lensUndo = [];
};

// A file name for a route: readable, and one route per name. When the readable form had to drop
// or replace characters (`/a/b` and `/a_b` are both `a_b`; non-Latin routes are all `_`), a short
// hash of the route keeps it apart from the others.
export const slugOf = (route) => {
  const trimmed = route.replace(/^\/|\/$/g, "");
  const readable = trimmed.replace(/[^a-zA-Z0-9._-]+/g, "_") || "index";
  if (readable === trimmed && !/^index(-[0-9a-f]{8})?$/.test(readable)) return readable;
  if (trimmed === "") return "index";
  return `${readable}-${createHash("sha256").update(route).digest("hex").slice(0, 8)}`;
};

async function captureAll(browser, base, routes, widths, out, opts) {
  for (const d of ["captures", "shots", "blobs", "fonts"]) mkdirSync(join(out, d), { recursive: true });
  const fontFaces = opts.fonts.faces; // css url → [{family, weight, style, url}]
  const queue = routes.map((r, i) => ({ r, i }));
  const results = new Array(routes.length);
  let firstCaptureMs = null;
  const worker = async () => {
    // One context per worker (the doc's measured sweet spot is 4–6).
    const ctx = await browser.newContext({ viewport: { width: widths[0], height: 900 }, deviceScaleFactor: 1, ...contextTls(base) });
    // Google Fonts: serve the browser the TrueType files vanGogh's text engine will use (what the
    // stylesheet gives a plain user agent) instead of WOFF2 subsets, so both draw the same faces.
    await ctx.route(/fonts\.googleapis\.com\/css/, async (route) => {
      try {
        const r = await fetch(route.request().url(), { headers: { "user-agent": "curl/8.0" } });
        await route.fulfill({ status: r.status, contentType: "text/css; charset=utf-8", body: await r.text() });
      } catch {
        await route.continue();
      }
    });
    const page = await ctx.newPage();
    const cdp = await ctx.newCDPSession(page);
    await cdp.send("DOM.enable");
    await cdp.send("CSS.enable");
    page.on("response", async (resp) => {
      const ct = resp.headers()["content-type"] ?? "";
      if (!ct.includes("text/css")) return;
      const url = resp.url();
      if (fontFaces.has(url)) return;
      fontFaces.set(url, []);
      try {
        fontFaces.set(url, parseFontFaces(await resp.text(), url));
      } catch {
        /* body gone */
      }
    });
    while (queue.length) {
      const { r, i } = queue.shift();
      const t0 = now();
      const entry = { route: r, slug: slugOf(r), captures: [] };
      try {
        const resp = await page.goto(new URL(r, base).href, { waitUntil: "load", timeout: 30000 });
        entry.status = resp?.status() ?? 0;
        const quiet = await prepare(page, opts);
        entry.quietMs = quiet.ms;
        if (quiet.capped) emit(opts, { event: "note", route: r, text: `${r}: still changing after ${quiet.ms} ms; captured as it was then` });
        entry.loadMs = Math.round(now() - t0);
        // @font-face rules the page holds that no text/css response carried: inline and injected
        // <style> sheets (a dev server delivers imported CSS as JS that injects a <style>, e.g.
        // KaTeX's fonts under `astro dev`), adopted sheets.
        for (const [key, list] of await pageFontFaces(page)) if (!fontFaces.has(key)) fontFaces.set(key, list);
        const routeOpts = { ...opts, pinHint: [] };
        for (const w of widths) {
          const c = await captureOne(page, cdp, w, out, entry.slug, routeOpts);
          const used = c.fonts;
          delete c.fonts;
          entry.captures.push(c);
          if (firstCaptureMs == null) firstCaptureMs = now();
          // The font files this screen needs come with it (fetched once, cached by URL).
          const added = await opts.fonts.forCapture(used);
          emit(opts, { event: "capture", route: r, width: w, file: c.file, fonts: added });
          opts.onCapture?.();
        }
      } catch (e) {
        entry.error = String(e?.message ?? e).split("\n")[0];
        emit(opts, { event: "routeFailed", route: r, error: entry.error });
      }
      entry.ms = Math.round(now() - t0);
      results[i] = entry;
      process.stderr.write(`  ${entry.error ? "✗" : "✓"} ${r} (${entry.ms} ms)\n`);
    }
    await ctx.close();
  };
  await Promise.all(Array.from({ length: Math.min(opts.workers, routes.length) }, worker));
  return { routes: results, firstCaptureMs };
}

// A page about to be captured: animations frozen, lazy content revealed (`settle`), then quiet
// (`settleQuiet`: content that renders after load — client-side diagrams, charts, data). A page
// that moves on by itself after load (an i18n `/` → `/en/` or auth redirect on the client) is
// prepared again as the document it lands on, a few times at most.
async function prepare(page, opts) {
  for (let hop = 0; ; hop++) {
    try {
      await page.addStyleTag({ content: FREEZE_CSS });
      await settle(page, opts.settle);
      const quiet = await settleQuiet(page);
      if (!quiet.navigated) return quiet;
    } catch (e) {
      if (!navigatedAway(e)) throw e;
    }
    if (hop >= 3) throw new Error("the page kept navigating to other pages by itself");
    await page.waitForLoadState("load", { timeout: 30000 }).catch(() => {});
  }
}

/** The page's document went away under an evaluation (it navigated). */
const navigatedAway = (e) => /Execution context was destroyed|because of a navigation|Cannot find context with specified id/i.test(String(e?.message ?? e));

// After the settle: wait until the page has had no DOM mutation and no network request for
// `quietMs`, at most `capMs` (records whether the cap was hit). `navigated`: the document it
// watched was replaced meanwhile (the caller prepares the new one). Its listeners always go.
async function settleQuiet(page, quietMs = 300, capMs = 2500) {
  const t0 = now();
  let inflight = 0;
  let lastNet = now();
  const onReq = () => {
    inflight++;
    lastNet = now();
  };
  const onDone = () => {
    inflight = Math.max(0, inflight - 1);
    lastNet = now();
  };
  page.on("request", onReq);
  page.on("requestfinished", onDone);
  page.on("requestfailed", onDone);
  // Which document is watched: a navigation replaces the window, and its token with it.
  const token = `${Date.now()}-${Math.random()}`;
  try {
    await page.evaluate((token) => {
      window.__lensDoc = token;
      window.__lensLastMutation = performance.now();
      window.__lensObserver?.disconnect();
      window.__lensObserver = new MutationObserver(() => (window.__lensLastMutation = performance.now()));
      window.__lensObserver.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
    }, token);
    let capped = false;
    for (;;) {
      await page.waitForTimeout(50);
      let sinceMutation;
      try {
        sinceMutation = await page.evaluate((token) => (window.__lensDoc === token ? performance.now() - window.__lensLastMutation : null), token);
      } catch (e) {
        if (navigatedAway(e)) return { ms: Math.round(now() - t0), capped: false, navigated: true };
        throw e;
      }
      if (sinceMutation === null) return { ms: Math.round(now() - t0), capped: false, navigated: true };
      if (sinceMutation >= quietMs && inflight === 0 && now() - lastNet >= quietMs) break;
      if (now() - t0 >= capMs) {
        capped = true;
        break;
      }
    }
    await page.evaluate(() => window.__lensObserver?.disconnect()).catch(() => {});
    return { ms: Math.round(now() - t0), capped, navigated: false };
  } finally {
    page.off("request", onReq);
    page.off("requestfinished", onDone);
    page.off("requestfailed", onDone);
  }
}

async function settle(page, extraMs) {
  await page.evaluate(async () => {
    for (const img of document.querySelectorAll("img[loading=lazy]")) img.loading = "eager";
    // Reveal scroll-triggered content, then come back to the top.
    const h = document.documentElement.scrollHeight;
    for (let y = 0; y < h; y += window.innerHeight) {
      window.scrollTo(0, y);
      await new Promise((r) => requestAnimationFrame(r));
    }
    window.scrollTo(0, 0);
    await document.fonts.ready;
    await Promise.all([...document.images].map((i) => (i.complete ? null : i.decode().catch(() => null))));
  });
  // Then `settleQuiet`: 300 ms without requests or DOM changes (§6.2; Playwright's
  // `networkidle` waits for 500 ms with no connection at all, which a dev server's open sockets
  // and long-polling apps rarely give, so it mostly ran into its 3 s timeout).
  if (extraMs) await page.waitForTimeout(extraMs);
}

async function captureOne(page, cdp, width, out, slug, opts) {
  const t0 = now();
  // Layout at a normal window (vh = 900 px), fixed and sticky boxes pinned where they are at the
  // top of the page (a static design can't scroll), then the screenshot taken in viewport tiles
  // while scrolling, so it shows exactly the layout the snapshot saw.
  const VH = 900;
  const frame = () => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  await page.setViewportSize({ width, height: VH });
  await page.evaluate(() => window.scrollTo(0, 0));
  await frame();
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all([...document.images].map((i) => (i.complete ? null : i.decode().catch(() => null))));
  });
  const tView = now();
  await page.evaluate(REMOVE_DEV_OVERLAYS, DEV_OVERLAYS);
  const h = VH;
  // Tag every element (the snapshot's attributes carry the tag) and read authored sizes.
  const prep = await page.evaluate((SPEC) => {
    const els = document.querySelectorAll("*");
    const spec = [];
    let i = 0;
    for (const el of els) {
      el.setAttribute("data-lens", String(i++));
      let m = null;
      try {
        m = el.computedStyleMap();
      } catch {
        /* not styleable */
      }
      spec.push(
        SPEC.map((p) => {
          try {
            const v = m?.get(p);
            return v == null ? null : String(v);
          } catch {
            return null;
          }
        }),
      );
    }
    const de = document.documentElement;
    return {
      spec,
      docWidth: Math.max(de.scrollWidth, document.body?.scrollWidth ?? 0),
      docHeight: Math.max(de.scrollHeight, document.body?.scrollHeight ?? 0),
      title: document.title,
    };
  }, SPEC);
  const tPrep = now();
  const snapshot = () =>
    cdp.send("DOMSnapshot.captureSnapshot", {
      computedStyles: STYLES,
      includePaintOrder: true,
      includeDOMRects: true,
      includeTextColorOpacities: false,
      includeBlendedBackgroundColors: false,
    });
  // Fixed and sticky boxes (found in a snapshot) are pinned where they are, then the snapshot is
  // taken again. The previous breakpoint's are pinned up front (they usually stay fixed).
  let pinned = 0;
  if (opts.pinHint?.length) {
    pinned = await page.evaluate(PIN, opts.pinHint);
    await frame();
  }
  let snap = await snapshot();
  const toPin = fixedBoxes(snap);
  if (toPin.length) {
    await page.evaluate(UNPIN);
    pinned = await page.evaluate(PIN, [...(opts.pinHint ?? []), ...toPin]);
    await frame();
    snap = await snapshot();
  }
  opts.pinHint = [...(opts.pinHint ?? []), ...toPin];
  const tPin = now();
  const tSnap = now();
  // Images: bytes for <img> sources and CSS background images, by URL.
  const images = await collectImages(page, snap, out);
  const svgs = await rasterizeSvgs(page, out);
  const embeds = await captureEmbeds(page, cdp, out);
  const fonts = await platformFonts(cdp, snap);
  const tExtras = now();
  let shot = null;
  const height = Math.min(prep.docHeight, 16384);
  const tiles = [];
  if (opts.shots) {
    shot = `shots/${slug}@${width}`;
    mkdirSync(join(out, shot), { recursive: true });
    for (let y = 0; y < height; y += VH) {
      const at = await page.evaluate((y) => {
        window.scrollTo(0, y);
        return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(window.scrollY))));
      }, y);
      const r = await cdp.send("Page.captureScreenshot", { format: "png", optimizeForSpeed: true });
      const f = `${shot}/${tiles.length}.png`;
      writeFileSync(join(out, f), Buffer.from(r.data, "base64"));
      tiles.push({ file: f, y: at });
      if (at + VH >= height) break;
    }
    await page.evaluate(() => window.scrollTo(0, 0));
  }
  await page.evaluate(UNPIN);
  const tShot = now();
  const file = `captures/${slug}@${width}.json`;
  writeFileSync(
    join(out, file),
    JSON.stringify({
      url: page.url(),
      width,
      viewportHeight: h,
      pinned,
      docWidth: prep.docWidth,
      docHeight: prep.docHeight,
      title: prep.title,
      spec: prep.spec,
      specProps: SPEC,
      styleProps: STYLES,
      images,
      svgs,
      embeds,
      fonts: fonts.byStyle,
      textFonts: fonts.byNode,
      snapshot: snap,
    }),
  );
  return {
    width,
    file,
    shot: shot ? `${shot}.png` : null,
    tiles,
    docHeight: prep.docHeight,
    fonts: fonts.byStyle,
    ms: {
      view: Math.round(tView - t0),
      tag: Math.round(tPrep - tView),
      snapshot: Math.round(tSnap - tPrep),
      extras: Math.round(tExtras - tSnap),
      screenshot: Math.round(tShot - tExtras),
      total: Math.round(now() - t0),
    },
  };
}

function saveBlob(out, bytes) {
  const hash = createHash("sha256").update(bytes).digest("hex");
  const p = join(out, "blobs", hash);
  if (!existsSync(p)) writeFileSync(p, bytes);
  return hash;
}

async function collectImages(page, snap, out) {
  const strings = snap.strings;
  const urls = new Set();
  for (const d of snap.documents) {
    const rare = d.nodes.currentSourceURL;
    if (rare) for (const v of rare.value) if (v >= 0) urls.add(strings[v]);
    const bgIdx = STYLES.indexOf("background-image");
    for (const st of d.layout.styles) {
      const v = st[bgIdx];
      if (v >= 0) for (const m of strings[v].matchAll(/url\((?:"([^"]*)"|'([^']*)'|([^)]*))\)/g)) urls.add(m[1] ?? m[2] ?? m[3]);
    }
  }
  const result = {};
  const list = [...urls].filter(Boolean);
  // Fetched in the page (its cookies, its cache); anything vanGogh can't decode (SVG, AVIF) is
  // rasterized by the page itself.
  const fetched = await page.evaluate(async (list) => {
    const toB64 = (buf) => {
      let s = "";
      const b = new Uint8Array(buf);
      for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
      return btoa(s);
    };
    const out = {};
    await Promise.all(
      list.map(async (u) => {
        try {
          const r = await fetch(u);
          const type = r.headers.get("content-type") ?? "";
          const buf = await r.arrayBuffer();
          if (/image\/(png|jpeg|gif)/.test(type)) {
            out[u] = { type, b64: toB64(buf) };
            return;
          }
          // Anything else (WebP, AVIF, SVG…) becomes a PNG: vectors at 2× their natural size.
          const img = new Image();
          img.src = URL.createObjectURL(new Blob([buf], { type }));
          await img.decode();
          const k = /svg/.test(type) || u.startsWith("data:image/svg") ? 2 : 1;
          const w = Math.max(1, Math.round((img.naturalWidth || 300) * k));
          const h = Math.max(1, Math.round((img.naturalHeight || 150) * k));
          const c = document.createElement("canvas");
          c.width = w;
          c.height = h;
          c.getContext("2d").drawImage(img, 0, 0, w, h);
          out[u] = { type: "image/png", b64: c.toDataURL("image/png").split(",")[1], rasterized: k };
        } catch (e) {
          out[u] = { error: String(e) };
        }
      }),
    );
    return out;
  }, list);
  for (const [u, f] of Object.entries(fetched)) {
    if (!f.b64) {
      result[u] = { error: f.error };
      continue;
    }
    result[u] = { hash: saveBlob(out, Buffer.from(f.b64, "base64")), type: f.type, scale: f.rasterized ? 1 / f.rasterized : 1 };
  }
  return result;
}

// Canvas, video, iframe, object and embed elements: pixels a layer tree can't hold, taken as
// clipped screenshots of just those boxes (only when the page has any), by `data-lens` tag.
async function captureEmbeds(page, cdp, out) {
  const list = await page.evaluate(() =>
    [...document.querySelectorAll("canvas, video, iframe, object, embed")]
      .map((el) => {
        const r = el.getBoundingClientRect();
        return { id: el.getAttribute("data-lens"), x: r.left + scrollX, y: r.top + scrollY, w: r.width, h: r.height };
      })
      .filter((e) => e.id && e.w >= 1 && e.h >= 1),
  );
  const result = {};
  for (const e of list) {
    try {
      const r = await cdp.send("Page.captureScreenshot", {
        format: "png",
        clip: { x: e.x, y: e.y, width: e.w, height: e.h, scale: 1 },
        captureBeyondViewport: true,
      });
      result[e.id] = { hash: saveBlob(out, Buffer.from(r.data, "base64")) };
    } catch (err) {
      result[e.id] = { error: String(err?.message ?? err) };
    }
  }
  return result;
}

// Inline SVGs → PNG at 2× (presentation styles inlined, so classes and currentColor survive).
// Spike 1 keeps them as image fills; vectors (vanGogh's SVG importer) come later.
async function rasterizeSvgs(page, out) {
  const list = await page.evaluate(async () => {
    const PROPS = ["fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "stroke-dasharray",
      "stroke-dashoffset", "opacity", "fill-opacity", "stroke-opacity", "fill-rule", "clip-rule", "color",
      "font-family", "font-size", "font-weight", "font-style", "text-anchor", "dominant-baseline", "visibility",
      "display", "stop-color", "stop-opacity", "paint-order", "letter-spacing"];
    const out = [];
    const svgs = [...document.querySelectorAll("svg")].filter((s) => !s.parentElement?.closest("svg"));
    for (const svg of svgs) {
      const r = svg.getBoundingClientRect();
      if (r.width < 0.5 || r.height < 0.5) continue;
      const clone = svg.cloneNode(true);
      const src = [svg, ...svg.querySelectorAll("*")];
      const dst = [clone, ...clone.querySelectorAll("*")];
      src.forEach((e, k) => {
        const cs = getComputedStyle(e);
        for (const p of PROPS) dst[k].style?.setProperty(p, cs.getPropertyValue(p));
      });
      clone.setAttribute("xmlns", "http://www.w3.org/2000/svg");
      clone.setAttribute("width", String(r.width));
      clone.setAttribute("height", String(r.height));
      clone.style.removeProperty("display");
      const id = svg.getAttribute("data-lens");
      try {
        const url = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(new XMLSerializer().serializeToString(clone));
        const img = new Image();
        img.src = url;
        await img.decode();
        const c = document.createElement("canvas");
        c.width = Math.max(1, Math.ceil(r.width * 2));
        c.height = Math.max(1, Math.ceil(r.height * 2));
        c.getContext("2d").drawImage(img, 0, 0, c.width, c.height);
        out.push({ id, w: c.width, h: c.height, b64: c.toDataURL("image/png").split(",")[1] });
      } catch (e) {
        out.push({ id, error: String(e) });
      }
    }
    return out;
  });
  const result = {};
  for (const s of list) {
    if (s.b64) result[s.id] = { hash: saveBlob(out, Buffer.from(s.b64, "base64")), w: s.w, h: s.h };
    else result[s.id] = { error: s.error };
  }
  return result;
}

// The font Chrome actually drew each distinct (family stack, weight, style) with.
// The fonts Chrome actually drew each text node with (`CSS.getPlatformFontsForNode`), by
// backend node id, plus the totals per (family stack, weight, style).
async function platformFonts(cdp, snap) {
  const strings = snap.strings;
  const d = snap.documents[0];
  const fi = STYLES.indexOf("font-family"), wi = STYLES.indexOf("font-weight"), si = STYLES.indexOf("font-style");
  // One text node per (stack, weight, style), plus every node with non-Latin characters (where a
  // stack's later font may have drawn it).
  const seenKeys = new Set();
  const textLayouts = [...new Set(d.textBoxes.layoutIndex)].filter((li) => {
    const st = d.layout.styles[li];
    const key = [strings[st[fi]], strings[st[wi]], strings[st[si]]].join("|");
    const text = d.layout.text[li] >= 0 ? strings[d.layout.text[li]] : "";
    if (/[^\u0000-\u024f\u2000-\u206f\u20a0-\u20cf\u2100-\u21ff]/.test(text)) return true;
    if (seenKeys.has(key)) return false;
    seenKeys.add(key);
    return true;
  });
  const backend = textLayouts.map((li) => d.nodes.backendNodeId[d.layout.nodeIndex[li]]);
  const keys = textLayouts.map((li) => {
    const st = d.layout.styles[li];
    return [strings[st[fi]], strings[st[wi]], strings[st[si]]].join("|");
  });
  let nodeIds;
  try {
    ({ nodeIds } = await cdp.send("DOM.pushNodesByBackendIdsToFrontend", { backendNodeIds: backend }));
  } catch {
    await cdp.send("DOM.getDocument", { depth: -1 });
    ({ nodeIds } = await cdp.send("DOM.pushNodesByBackendIdsToFrontend", { backendNodeIds: backend }));
  }
  const byNode = {};
  const totals = {};
  await Promise.all(
    nodeIds.map(async (nodeId, i) => {
      try {
        const { fonts } = await cdp.send("CSS.getPlatformFontsForNode", { nodeId });
        fonts.sort((a, b) => b.glyphCount - a.glyphCount);
        const list = fonts.map((f) => ({ family: f.familyName, ps: f.postScriptName, custom: f.isCustomFont, glyphs: f.glyphCount }));
        byNode[backend[i]] = list;
        const t = (totals[keys[i]] ??= {});
        for (const f of list) {
          t[f.family] ??= { ...f, glyphs: 0 };
          t[f.family].glyphs += f.glyphs;
        }
      } catch {
        /* node gone */
      }
    }),
  );
  const out = {};
  for (const [k, t] of Object.entries(totals)) out[k] = Object.values(t).sort((a, b) => b.glyphs - a.glyphs);
  return { byStyle: out, byNode };
}

export function splitStack(stack) {
  return stack.split(",").map((f) => f.trim().replace(/^['"]|['"]$/g, "")).filter(Boolean);
}

/**
 * The page's own @font-face rules, from every stylesheet its document can read (same-origin and
 * inline/injected ones; cross-origin sheets throw on `cssRules` and come from their response
 * instead), keyed `sheet:<href or page url#n>`, each URL resolved against its sheet.
 */
async function pageFontFaces(page) {
  return page.evaluate(() => {
    const out = [];
    const sheets = [...document.styleSheets, ...(document.adoptedStyleSheets ?? [])];
    sheets.forEach((sheet, n) => {
      let rules;
      try {
        rules = sheet.cssRules;
      } catch {
        return;
      }
      const base = sheet.href ?? document.baseURI;
      const faces = [];
      const walk = (list) => {
        for (const rule of list) {
          if (rule instanceof CSSFontFaceRule) {
            const st = rule.style;
            const family = st.getPropertyValue("font-family").trim().replace(/^['"]|['"]$/g, "");
            const src = st.getPropertyValue("src");
            const urls = [...src.matchAll(/url\(\s*['"]?([^'")]+)['"]?\s*\)\s*(?:format\(\s*['"]?([^'")]+)['"]?\s*\))?/g)].map((u) => ({
              url: new URL(u[1], base).href,
              format: u[2] ?? null,
            }));
            if (family && urls.length)
              faces.push({
                family,
                weight: st.getPropertyValue("font-weight").trim() || "400",
                style: st.getPropertyValue("font-style").trim() || "normal",
                range: st.getPropertyValue("unicode-range").trim() || null,
                urls,
              });
          } else if (rule.cssRules) walk(rule.cssRules);
        }
      };
      walk(rules);
      if (faces.length) out.push([`sheet:${sheet.href ?? `${location.href}#${n}`}`, faces]);
    });
    return out;
  });
}

function parseFontFaces(css, base) {
  const faces = [];
  for (const m of css.matchAll(/@font-face\s*{([^}]*)}/g)) {
    const body = m[1];
    const get = (p) => body.match(new RegExp(`${p}\\s*:\\s*([^;]+)`))?.[1]?.trim();
    const family = get("font-family")?.replace(/^['"]|['"]$/g, "");
    const src = get("src") ?? "";
    const urls = [...src.matchAll(/url\(\s*['"]?([^'")]+)['"]?\s*\)\s*(?:format\(\s*['"]?([^'")]+)['"]?\s*\))?/g)].map(
      (u) => ({ url: new URL(u[1], base).href, format: u[2] ?? null }),
    );
    if (family && urls.length)
      faces.push({ family, weight: get("font-weight") ?? "400", style: get("font-style") ?? "normal", range: get("unicode-range") ?? null, urls });
  }
  return faces;
}

// Font files for the custom families Chrome used. Google Fonts serves TrueType to a plain user
// agent, so their stylesheets are fetched again that way (Skia reads TTF/OTF; WOFF2 needs a
// decoder). Each family/weight/style is written once; vanGogh registers them by family.
// Font files rarely change: kept in ~/.cache/vangogh-lens/fonts by URL.
async function cachedFetch(url) {
  const dir = join(homedir(), ".cache", "vangogh-lens", "font-cache");
  mkdirSync(dir, { recursive: true });
  const p = join(dir, createHash("sha256").update(url).digest("hex"));
  if (existsSync(p)) return readFileSync(p);
  const r = await fetch(url);
  if (!r.ok) throw new Error(`${r.status} ${url}`);
  const bytes = Buffer.from(await r.arrayBuffer());
  writeFileSync(p, bytes);
  return bytes;
}

// The web font files of a run, fetched as the captures that use them finish: `forCapture(fonts)`
// (a capture's `fonts`: stack|weight|style → fonts Chrome drew with) returns the files new with
// it; `all()` every file so far plus any face whose stylesheet arrived late.
function fontDownloader(dir) {
  const faces = new Map(); // stylesheet url → its @font-face rules
  const used = new Set(); // families a capture drew with a web font
  const seen = new Set();
  const files = [];
  const googleCss = new Map();
  let lock = Promise.resolve();
  const fetchUsed = async () => {
    const added = [];
    for (const [cssUrl, list0] of faces) {
      let list = list0;
      if (cssUrl.includes("fonts.googleapis.com")) {
        if (!googleCss.has(cssUrl)) {
          try {
            const text = await (await fetch(cssUrl, { headers: { "user-agent": "curl/8.0" } })).text();
            googleCss.set(cssUrl, parseFontFaces(text, cssUrl));
          } catch {
            googleCss.set(cssUrl, null); // keep the woff2 list
          }
        }
        list = googleCss.get(cssUrl) ?? list0;
      }
      for (const f of list) {
        if (!used.has(f.family)) continue;
        const src = f.urls.find((u) => /truetype|opentype/.test(u.format ?? "") || /\.(ttf|otf)(\?|$)/.test(u.url)) ?? f.urls[0];
        const key = `${f.family}|${f.weight}|${f.style}|${src.url}`;
        if (seen.has(key)) continue;
        seen.add(key);
        let entry;
        try {
          const bytes = await cachedFetch(src.url);
          const hash = createHash("sha256").update(bytes).digest("hex").slice(0, 16);
          const ext = (src.url.match(/\.(ttf|otf|woff2?)(\?|$)/)?.[1]) ?? (src.format?.includes("woff2") ? "woff2" : "ttf");
          const file = `${f.family.replace(/[^a-zA-Z0-9]+/g, "-")}-${hash}.${ext}`;
          writeFileSync(join(dir, file), bytes);
          entry = { family: f.family, weight: f.weight, style: f.style, range: f.range, file };
        } catch (e) {
          entry = { family: f.family, weight: f.weight, style: f.style, error: String(e) };
        }
        files.push(entry);
        added.push(entry);
      }
    }
    return added;
  };
  const serial = (fn) => {
    const run = lock.then(fn);
    lock = run.catch(() => {});
    return run;
  };
  return {
    faces,
    forCapture: (capFonts) =>
      serial(async () => {
        // Web fonts are named by their @font-face family (the platform name can differ:
        // "Merriweather" draws as "Merriweather Light"), so every family of a stack that drew
        // with a custom font counts.
        for (const [key, v] of Object.entries(capFonts ?? {})) {
          if (!Array.isArray(v) || !v.some((f) => f.custom)) continue;
          for (const fam of splitStack(key.split("|")[0])) used.add(fam);
        }
        return fetchUsed();
      }),
    all: () => serial(async () => (await fetchUsed(), files)),
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  main().catch((e) => {
    console.error(e);
    process.exit(1);
  });
}
