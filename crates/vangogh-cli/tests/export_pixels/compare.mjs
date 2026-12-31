// The export pixel test's browser half (tests/integration/export_pixels.rs):
//   node compare.mjs <dir>
// <dir> holds canvas.png (vanGogh's picture of the page at 2x), cells.json (the boxes' names, in
// order) and out/{html,react,tailwind}: each format's download (code, fonts/). Every export is
// drawn by Chrome at 2x and each 180 x 110 box compared with the canvas; writes <dir>/report.json
// ({ format: [share of differing pixels per box, %] }) and side-<format>.png (canvas | export).
// Needs the web app's node_modules (Playwright, React, Vite), Chrome (VANGOGH_CHROME, else
// /usr/bin/google-chrome) and Tailwind CSS 3's command-line tool (VANGOGH_TAILWIND).
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";

const dir = process.argv[2];
const web = createRequire(new URL("../../../../apps/web/package.json", import.meta.url));
const { chromium } = web("playwright-core");
const React = web("react");
const { renderToStaticMarkup } = web("react-dom/server");
const { transformWithOxc } = await import(pathToFileURL(web.resolve("vite")).href);
const chrome = process.env.VANGOGH_CHROME || "/usr/bin/google-chrome";
const tailwind = process.env.VANGOGH_TAILWIND;
if (!tailwind || !existsSync(tailwind)) throw new Error("set VANGOGH_TAILWIND to Tailwind CSS 3's tailwindcss executable");

const cells = JSON.parse(readFileSync(`${dir}/cells.json`, "utf8"));
const W = 180, H = 110, G = 12, COLS = 6;
const boxes = cells.map((_, i) => ({ x: G + (i % COLS) * (W + G), y: G + Math.floor(i / COLS) * (H + G) }));
const width = COLS * (W + G) + G, height = Math.ceil(cells.length / COLS) * (H + G) + G;

/**
 * A generated component as static markup. Its stylesheet imports are the page's (a CSS module's
 * `styles.x` is the class `x`); it imports nothing else.
 */
async function markup(file) {
  const src = readFileSync(file, "utf8")
    .replace(/^import styles from "[^"]+\.module\.css";$/m, "const styles = new Proxy({}, { get: (_, k) => String(k) });")
    .replace(/^import "[^"]+\.css";$/gm, "")
    .replace(/^export default function /m, "module.exports.default = function ");
  if (/^import /m.test(src)) throw new Error(`${file} imports more than stylesheets`);
  const { code } = await transformWithOxc(src, "component.tsx", { jsx: { runtime: "classic" } });
  const module = { exports: {} };
  new Function("module", "React", code)(module, React);
  return renderToStaticMarkup(React.createElement(module.exports.default));
}

/** A page of a component's markup with its stylesheets, beside its fonts/ folder. */
function page(folder, body, css) {
  const file = `${dir}/out/${folder}/index.html`;
  writeFileSync(file, `<!doctype html><html><head><meta charset="utf-8"><style>${css}</style></head><body style="margin:0">${body}</body></html>`);
  return file;
}

const read = (f) => (existsSync(f) ? readFileSync(f, "utf8") : "");
const pages = { html: `${dir}/out/html/features.html` };
{
  const out = `${dir}/out/react`;
  const reset = "*,*::before,*::after{box-sizing:border-box;margin:0}";
  pages.react = page("react", await markup(`${out}/Features.tsx`), reset + read(`${out}/fonts.css`) + read(`${out}/Features.module.css`));
}
{
  const out = `${dir}/out/tailwind`;
  writeFileSync(`${out}/tw.css`, "@tailwind base;\n@tailwind components;\n@tailwind utilities;\n");
  writeFileSync(`${out}/tw.config.cjs`, `module.exports = { content: [${JSON.stringify(`${out}/Features.tsx`)}] };`);
  execFileSync(tailwind, ["-c", `${out}/tw.config.cjs`, "-i", `${out}/tw.css`, "-o", `${out}/tw.out.css`], { stdio: "ignore" });
  pages.tailwind = page("tailwind", await markup(`${out}/Features.tsx`), read(`${out}/fonts.css`) + read(`${out}/tw.out.css`));
}

// Chrome lays boxes out on whole CSS pixels at 2x the way vanGogh does at 1x; the picture is 2x.
const browser = await chromium.launch({ executablePath: chrome, args: ["--font-render-hinting=none", "--disable-lcd-text"] });
const tab = await (await browser.newContext({ viewport: { width, height }, deviceScaleFactor: 2 })).newPage();
const shots = {};
for (const [name, file] of Object.entries(pages)) {
  await tab.goto(pathToFileURL(file).href);
  await tab.evaluate(() => document.fonts.ready);
  const fonts = await tab.evaluate(() => [...document.fonts].filter((f) => f.status === "loaded").map((f) => f.family));
  if (!fonts.length) throw new Error(`${name}: the export's fonts didn't load`);
  shots[name] = (await tab.screenshot({ clip: { x: 0, y: 0, width, height } })).toString("base64");
}

// A pixel differs when a channel is off by more than 48 of 255.
await tab.setContent("<canvas></canvas>");
const canvas = readFileSync(`${dir}/canvas.png`).toString("base64");
const result = await tab.evaluate(async ({ canvas, shots, boxes, W, H }) => {
  const load = (b64) => new Promise((ok, fail) => { const i = new Image(); i.onload = () => ok(i); i.onerror = fail; i.src = `data:image/png;base64,${b64}`; });
  const pixels = (img) => { const c = document.createElement("canvas"); c.width = img.width; c.height = img.height; const g = c.getContext("2d"); g.drawImage(img, 0, 0); return g.getImageData(0, 0, c.width, c.height); };
  const baseImg = await load(canvas);
  const base = pixels(baseImg);
  const report = {}, sides = {};
  for (const [name, b64] of Object.entries(shots)) {
    const img = await load(b64);
    const p = pixels(img);
    report[name] = boxes.map(({ x, y }) => {
      let bad = 0;
      for (let yy = y * 2; yy < (y + H) * 2; yy++) for (let xx = x * 2; xx < (x + W) * 2; xx++) {
        const i = (yy * base.width + xx) * 4;
        if (Math.max(Math.abs(base.data[i] - p.data[i]), Math.abs(base.data[i + 1] - p.data[i + 1]), Math.abs(base.data[i + 2] - p.data[i + 2])) > 48) bad++;
      }
      return Math.round((1000 * bad) / (W * H * 4)) / 10;
    });
    const c = document.createElement("canvas"); c.width = W * 4 + 12; c.height = boxes.length * (H * 2 + 8);
    const g = c.getContext("2d"); g.fillStyle = "#555"; g.fillRect(0, 0, c.width, c.height);
    boxes.forEach(({ x, y }, k) => {
      g.drawImage(baseImg, x * 2, y * 2, W * 2, H * 2, 0, k * (H * 2 + 8), W * 2, H * 2);
      g.drawImage(img, x * 2, y * 2, W * 2, H * 2, W * 2 + 12, k * (H * 2 + 8), W * 2, H * 2);
    });
    sides[name] = c.toDataURL("image/png").split(",")[1];
  }
  return { report, sides };
}, { canvas, shots, boxes, W, H });
await browser.close();
for (const [name, b64] of Object.entries(result.sides)) writeFileSync(`${dir}/side-${name}.png`, Buffer.from(b64, "base64"));
writeFileSync(`${dir}/report.json`, JSON.stringify(result.report));
