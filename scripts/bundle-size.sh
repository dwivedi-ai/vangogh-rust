#!/usr/bin/env bash
# Shipped bundle sizes (raw, gzip -9, brotli -11) of the browser engine, the layout module and the
# web app's JS, against the baseline in scripts/bundle-sizes.json (docs/14: alert above +2%). The
# app's JS is two lines: initial (the entry chunk and everything it imports statically, from Vite's
# manifest) and lazy (chunks loaded by dynamic import(), and workers); each has its own baseline.
#   bash scripts/bundle-size.sh            # print the table
#   bash scripts/bundle-size.sh --check    # exit 1 when a gzip or brotli size grew more than 2%
#   bash scripts/bundle-size.sh --update   # write the current sizes as the new baseline
# Build first: pnpm build:wasm && pnpm build:layout && pnpm --filter @vangogh/web build (it writes the
# manifest the initial/lazy split reads).
set -euo pipefail
cd "$(dirname "$0")/.."
exec node - "${1:-}" <<'EOF'
const { readFileSync, readdirSync, existsSync, writeFileSync } = require("node:fs");
const { gzipSync, brotliCompressSync, constants } = require("node:zlib");
const mode = process.argv[2];
const BASELINE = "scripts/bundle-sizes.json";
const LIMIT = 1.02;
const pub = "apps/web/public";
const dist = process.env.VANGOGH_WEB_DIST || "apps/web/dist";
const manifestPath = `${dist}/.vite/manifest.json`;
/** The app's JS chunks: initial (entry + static imports) and lazy (everything else). */
function webChunks() {
  if (!existsSync(manifestPath)) return { initial: [], lazy: [] };
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  const initial = new Set();
  const visit = (key) => {
    const c = manifest[key];
    if (!c || initial.has(c.file)) return;
    initial.add(c.file);
    for (const k of c.imports ?? []) visit(k);
  };
  for (const [key, c] of Object.entries(manifest)) if (c.isEntry) visit(key);
  const all = readdirSync(`${dist}/assets`).filter((f) => f.endsWith(".js")).map((f) => `assets/${f}`);
  const files = (keep) => all.filter(keep).map((f) => `${dist}/${f}`);
  return { initial: files((f) => initial.has(f)), lazy: files((f) => !initial.has(f)) };
}
const web = webChunks();
const bundles = {
  "engine/vangogh_engine.wasm": [`${pub}/engine/vangogh_engine.wasm`],
  "engine/vangogh-engine.js": [`${pub}/engine/vangogh-engine.js`],
  "layout/vangogh_layout_bg.wasm": [`${pub}/layout/vangogh_layout_bg.wasm`],
  "web/initial (entry + static imports)": web.initial,
  "web/lazy (dynamic imports, workers)": web.lazy,
};
const size = (files) => {
  const s = { raw: 0, gzip: 0, brotli: 0 };
  for (const f of files) {
    const b = readFileSync(f);
    s.raw += b.length;
    s.gzip += gzipSync(b, { level: 9 }).length;
    s.brotli += brotliCompressSync(b, { params: { [constants.BROTLI_PARAM_QUALITY]: 11 } }).length;
  }
  return s;
};
const now = {};
for (const [name, files] of Object.entries(bundles)) {
  if (!files.length || !files.every(existsSync)) {
    console.error(`missing: ${name} (build it first)`);
    if (mode) process.exit(1);
    continue;
  }
  now[name] = size(files);
}
const base = existsSync(BASELINE) ? JSON.parse(readFileSync(BASELINE, "utf8")) : {};
const kb = (n) => `${(n / 1024).toFixed(1)} KiB`;
const pct = (a, b) => (b ? `${a >= b ? "+" : ""}${((a / b - 1) * 100).toFixed(2)}%` : "new");
let over = 0;
for (const [name, s] of Object.entries(now)) {
  const b = base[name];
  const grew = b && (s.gzip > b.gzip * LIMIT || s.brotli > b.brotli * LIMIT);
  if (grew) over++;
  console.log(
    `${grew ? "OVER" : "ok  "} ${name.padEnd(38)} raw ${kb(s.raw).padStart(12)}  gzip ${kb(s.gzip).padStart(11)} (${pct(s.gzip, b?.gzip)})  brotli ${kb(s.brotli).padStart(11)} (${pct(s.brotli, b?.brotli)})`,
  );
}
if (mode === "--update") {
  writeFileSync(BASELINE, `${JSON.stringify(now, null, 2)}\n`);
  console.log(`wrote ${BASELINE}`);
} else if (mode === "--check") {
  const missing = Object.keys(now).filter((n) => !base[n]);
  if (missing.length) console.log(`no baseline for: ${missing.join(", ")} (run --update)`);
  if (over || missing.length) process.exit(1);
  console.log(`bundle sizes within +${Math.round((LIMIT - 1) * 100)}% of the baseline`);
}
EOF
