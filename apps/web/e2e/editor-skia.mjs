// The Skia canvas (P0.8.5) against a real vangogh-server: the Rust engine draws the page in WebGL,
// follows edits, previews and undo; without the engine the editor falls back to SVG.
// Prerequisites as for editor-smoke.mjs, plus `pnpm build:wasm`.   node apps/web/e2e/editor-skia.mjs [screenshot-dir]

import { readFileSync, writeFileSync } from "node:fs";
import { BASE, byKind, helpers, launch } from "./lib.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch();
let fileId = "";
const { check, exec, doc, until, poll, drag, shot, frames, boxOf, settled } = helpers(page, () => fileId);

/** Color of the canvas pixel at a page point (from a screenshot, so it's what the user sees). */
const pixel = async (x, y) => {
  const png = await page.screenshot({ clip: { x: Math.round(x), y: Math.round(y), width: 1, height: 1 } });
  return page.evaluate(async (b64) => {
    const img = new Image();
    img.src = `data:image/png;base64,${b64}`;
    await img.decode();
    const c = document.createElement("canvas");
    c.width = c.height = 1;
    const g = c.getContext("2d");
    g.drawImage(img, 0, 0);
    return [...g.getImageData(0, 0, 1, 1).data.slice(0, 3)];
  }, png.toString("base64"));
};
const near = (a, b, tol = 6) => a.every((v, i) => Math.abs(v - b[i]) <= tol);

/**
 * Text in an installed family and in other scripts (the engine gets them from the server): the
 * multi-script corpus of crates/vangogh-render/tests/multiscript.rs, under a line in `family`.
 */
const SCRIPTS = (family) => `
<Screen name="Scripts" device="custom" x=-1400 y=0 w=480 h=340 fill="#FFFFFF">
  <Text name="Family" x=16 y=6 size=24 font="${family}" fill="#1E1E1E">The quick brown fox</Text>
  <Text name="Arabic" x=16 y=52 size=22 fill="#1E1E1E">مرحبا بالعالم</Text>
  <Text name="Hebrew" x=16 y=92 size=22 fill="#1E1E1E">שלום עולם</Text>
  <Text name="Mixed" x=16 y=132 size=20 fill="#1E1E1E">Hello مرحبا world</Text>
  <Text name="RTL right" x=16 y=168 w=448 size=18 align="right" fill="#1E1E1E">العربية (123) والعبرية עברית</Text>
  <Text name="Devanagari" x=16 y=204 size=22 fill="#1E1E1E">नमस्ते दुनिया</Text>
  <Text name="CJK" x=16 y=244 size=22 fill="#1E1E1E">你好，世界 こんにちは 안녕</Text>
  <Text name="Emoji" x=16 y=288 size=22 fill="#1E1E1E">Emoji 😀 🎉 👍🏽</Text>
</Screen>`;

/** The parity fixture: vangogh-render's kitchen sink (crates/vangogh-render/tests/golden.rs), off to the side. */
const PARITY = `
<Screen name="Parity" device="custom" x=-2000 y=0 w=480 h=360 fill="#F4F5F7" radius=16 clip>
  <Rect name="Card" x=24 y=24 w=200 h=120 fill="#FFFFFF" radius=12 stroke="#D7DAE0" strokeWeight=1 shadow="0 8 24 0 #0000002E"/>
  <Text name="Title" x=40 y=40 size=20 weight=600 fill="#1E1E1E">Hello, vanGogh</Text>
  <Text name="Body" x=40 y=72 w=168 size=13 fill="#5C6370">Skia draws the same document as the web canvas.</Text>
  <Ellipse name="Orb" x=256 y=24 w=96 h=96 fill="radial-gradient(#5298ED, #1473E6)" innerShadow="0 -6 12 0 #00000059"/>
  <Star name="Rating" x=372 y=28 w=84 h=84 points=5 inner=0.45 fill="#F5A623" stroke="#B3730C" strokeWeight=2 strokeAlign="outside"/>
  <Rect name="Gradient" x=24 y=168 w=200 h=64 radius=8 fill="linear-gradient(90deg, #2D9D78, #1473E6)"/>
  <Rect name="Dashed" x=24 y=248 w=200 h=88 radius=8 fill="none" stroke="#D7373F" strokeWeight=2 dash="6 4" strokeAlign="center"/>
  <Vector name="Ring" x=256 y=144 d="M0 0 H96 V96 H0 Z M24 24 V72 H72 V24 Z" fillRule="evenodd" fill="#2680EB"/>
  <Vector name="Check" x=376 y=152 d="M2 24 L28 50 L80 2" stroke="#2D9D78" strokeWeight=8 cap="round" join="round"/>
  <Line name="Arrow" x1=256 y1=272 x2=440 y2=272 stroke="#1E1E1E" strokeWeight=2 arrow="end"/>
  <Ellipse name="Blurred" x=380 y=290 w=40 h=40 fill="#D7373F" blur=6/>
  <Rect name="Multiply" x=300 y=296 w=60 h=40 fill="#F5A623" blend="multiply" opacity=0.8/>
</Screen>`;
const GRAY = [0xd9, 0xd9, 0xd9]; // a new rectangle's fill
const PAGE_BG = [0x1e, 0x1e, 0x1e];

try {
  const engine = await page.request.get(`${BASE}/engine/vangogh-engine.js`);
  if (!engine.ok() || !(await engine.text()).includes("createVanGoghEngine")) {
    console.log("SKIPPED: build the engine first (pnpm build:wasm)");
    process.exit(0);
  }
  const project = await (await page.request.post(`${BASE}/api/projects`, { data: { name: `Skia ${Date.now() % 100000}` } })).json();
  const file = await (await page.request.post(`${BASE}/api/projects/${project.id}/files`, { data: { name: "Skia" } })).json();
  fileId = file.id;
  await page.goto(`${BASE}/files/${fileId}`);
  await page.getByText("Saved", { exact: true }).waitFor();
  await page.locator(".canvas__skia").waitFor();
  const c = await page.locator("[data-canvas-root]").boundingBox();

  // Draw a rectangle: the engine applies the server's ops and draws it.
  await page.keyboard.press("r");
  await drag({ x: c.x + 400, y: c.y + 300 }, { x: c.x + 520, y: c.y + 400 });
  const nodes = await until((n) => byKind(n, "rectangle").length === 1, "the Rectangle tool creates a rectangle");
  const rect = byKind(nodes, "rectangle")[0];
  await poll(async () => near(await pixel(c.x + 460, c.y + 350), GRAY), "Skia draws it (its fill is on the canvas)");

  // Move it: the canvas follows the drag preview and the commit.
  await page.keyboard.press("Escape");
  await page.mouse.move(c.x + 460, c.y + 350);
  await page.mouse.down();
  await page.mouse.move(c.x + 560, c.y + 350, { steps: 6 });
  await poll(async () => near(await pixel(c.x + 590, c.y + 350), GRAY), "the drag preview is drawn while moving");
  await page.mouse.up();
  await until((n) => n[rect.id].transform.e > rect.transform.e + 50, "the move commits (node.translate)");
  await poll(async () => near(await pixel(c.x + 420, c.y + 350), PAGE_BG), "the old spot is empty");
  // A page without a colour of its own shows the theme's canvas, drawn by the engine: a theme
  // change reaches it without an edit (the light theme's canvas is #F7F5F0).
  const engineAt = (x, y) => page.evaluate(([x, y]) => [...window.__vangoghTest.pixels(x, y, 1, 1).data].slice(0, 3), [x, y]);
  const theme = await page.evaluate(() => document.documentElement.dataset.theme);
  await page.evaluate(() => { document.documentElement.dataset.theme = "light"; });
  await poll(async () => near(await engineAt(c.x + 420, c.y + 350), [0xf7, 0xf5, 0xf0], 1), "the light theme's canvas reaches the engine");
  await page.evaluate((t) => { document.documentElement.dataset.theme = t; }, theme);
  await poll(async () => near(await engineAt(c.x + 420, c.y + 350), PAGE_BG, 1), "and the dark one again");
  check(near(await pixel(c.x + 590, c.y + 350), GRAY), "it is drawn at the new spot");
  await shot(OUT, "skia-editor");

  // Undo: the server's inverse ops reach the engine too.
  await page.keyboard.press("Control+z");
  await until((n) => n[rect.id].transform.e === rect.transform.e, "⌘Z moves it back");
  await poll(async () => near(await pixel(c.x + 460, c.y + 350), GRAY), "the canvas shows the undo");

  // What the engine reads back is what the user sees (the eyedropper's and the parity checks' path).
  const read = await page.evaluate(([x, y]) => window.__vangoghTest.pixels(x, y, 1, 1), [c.x + 460, c.y + 350]);
  check(read && near(read.data.slice(0, 3), GRAY), `the engine reads back its pixels (${read?.data})`);

  // Outline mode (⌘Y) is drawn by the engine too: outlines, no fills.
  await page.keyboard.press("Control+y");
  await poll(async () => near(await pixel(c.x + 460, c.y + 350), PAGE_BG), "outline mode: no fill");
  check(!near(await pixel(c.x + 400, c.y + 350), PAGE_BG, 20), "…a gray outline on its edge");
  await shot(OUT, "skia-outline");
  await page.keyboard.press("Control+y");
  await poll(async () => near(await pixel(c.x + 460, c.y + 350), GRAY), "⌘Y again: filled");

  // Drags that change the layer tree draw from the engine's whole-document preview.
  await page.keyboard.press("f");
  await drag({ x: c.x + 700, y: c.y + 250 }, { x: c.x + 1000, y: c.y + 520 });
  const frame = byKind(await until((n) => byKind(n, "frame").length === 1, "a frame to drop into"), "frame")[0];
  await settled(); // the page has it too (it selects the new frame when the answer arrives)
  await page.keyboard.press("Escape");
  await page.mouse.move(c.x + 460, c.y + 350);
  await page.mouse.down();
  await page.mouse.move(c.x + 850, c.y + 375, { steps: 8 });
  await poll(async () => near(await pixel(c.x + 820, c.y + 375), GRAY) && near(await pixel(c.x + 460, c.y + 350), PAGE_BG), "dragging into the frame: drawn inside it, gone from its old spot");
  await page.mouse.up();
  await until((n) => n[rect.id].parent === frame.id, "the drop reparents it into the frame");
  // ⌥-drag: the copy left behind and the moving original both show.
  await page.keyboard.down("Alt");
  await page.mouse.move(c.x + 850, c.y + 375);
  await page.mouse.down();
  await page.mouse.move(c.x + 850, c.y + 435, { steps: 6 });
  await poll(async () => near(await pixel(c.x + 820, c.y + 335), GRAY) && near(await pixel(c.x + 820, c.y + 480), GRAY), "⌥-drag: the copy stays and the original moves");
  await shot(OUT, "skia-alt-drag");
  await page.mouse.up();
  await page.keyboard.up("Alt");
  await until((n) => byKind(n, "rectangle").length === 2, "the ⌥-drag duplicates it");

  // At 800 %: the pixel grid over the drawing (⌘' hides it), and pixel preview.
  await page.keyboard.press("o");
  await drag({ x: c.x + 200, y: c.y + 500 }, { x: c.x + 260, y: c.y + 550 });
  await until((n) => byKind(n, "ellipse").length === 1, "an ellipse");
  await settled(); // selected once the page has it: ⇧2 zooms to it
  await page.keyboard.press("Shift+2");
  const zoom = async () => Number((await page.locator(".topbar__zoom").textContent()).replace("%", "")) / 100;
  // Exactly 800 % (a zoom step), the 60×50 ellipse in view.
  while ((await zoom()) > 8) await page.keyboard.press("Control+-");
  while ((await zoom()) < 8) await page.keyboard.press("Control+=");
  const z = await zoom();
  await frames();
  /** One row of what the engine drew: [r, g, b] per device pixel. */
  const row = async (x, y, w) => {
    const p = await page.evaluate(([x, y, w]) => window.__vangoghTest.pixels(x, y, w, 1), [x, y, w]);
    if (!p) throw new Error(`no engine pixels at ${JSON.stringify({ x, y, w, canvas: await page.locator(".canvas__skia").boundingBox() })}`);
    return Array.from({ length: p.width }, (_, i) => p.data.slice(i * 4, i * 4 + 3));
  };
  // The grid is an overlay: compare what the user sees (screenshot) with what the engine drew.
  const mid = { x: c.x + c.width / 2, y: c.y + c.height / 2 };
  // Two rows half a page pixel apart: at most one lies on a horizontal grid line.
  const shown = async (dy) => {
    const out = [];
    for (let i = 0; i < Math.ceil(z) * 2; i++) out.push(await pixel(mid.x + i, mid.y + dy));
    return out;
  };
  const engineRow = await row(mid.x, mid.y, Math.ceil(z) * 2);
  const lines = async () => {
    const counts = [];
    for (const dy of [0, Math.floor(z / 2)]) counts.push((await shown(dy)).filter((p, i) => !near(p, engineRow[i], 3)).length);
    return Math.min(...counts);
  };
  const withGrid = await lines();
  check(withGrid >= 1 && withGrid <= 3, `at ${Math.round(z * 100)} % the pixel grid draws a line per page pixel (${withGrid} in ${Math.ceil(z) * 2} px)`);
  await page.keyboard.press("Control+'");
  await frames();
  check((await lines()) === 0, "⌘' hides the pixel grid");
  await page.keyboard.press("Control+'");
  // Pixel preview: the ellipse's edge as 1× pixels, enlarged (blocks of z px), not a smooth curve.
  const el = byKind(await doc(), "ellipse")[0];
  const eb = await boxOf(el.id);
  const ey = Math.round(eb.y + eb.height * 0.12);
  /** Longest run of colors between the background and the fill along the edge row. */
  const ramp = async () => {
    const r = await row(eb.x - z * 2, ey, eb.width / 2);
    const inner = r.map((p) => !near(p, r[0], 4) && !near(p, r[r.length - 1], 4));
    let best = 0;
    let run = 0;
    for (const v of inner) best = Math.max(best, (run = v ? run + 1 : 0));
    return best;
  };
  check((await ramp()) <= 3, "smooth edge without pixel preview");
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.getByRole("menuitem", { name: "View", exact: true }).click();
  await page.getByRole("menuitemcheckbox", { name: "Pixel preview" }).click();
  await poll(async () => (await ramp()) >= Math.floor(z) - 1, "View ▸ Pixel preview: the edge in 1× pixel blocks");
  await shot(OUT, "skia-pixel-preview");
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.getByRole("menuitem", { name: "View", exact: true }).click();
  await page.getByRole("menuitemcheckbox", { name: "Pixel preview" }).click();
  await poll(async () => (await ramp()) <= 3, "…and off again");

  // P0.8.6b: what the engine draws in the browser matches the server's native render of the same
  // layers (docs/PHASE5_GATE.md §5: ≤ 1 % of pixels off by > 8/255, ≤ 0.2 % by > 24/255).
  /** Put `markup`'s screen `name` on whole pixels at 100 %, and compare the engine with the server. */
  const parity = async (name, markup) => {
    await page.keyboard.press("Escape");
    await exec("markup.apply", { markup });
    const screen = byKind(await until((n) => byKind(n, "frame").some((f) => f.name === name), `the ${name} fixture`), "frame").find((f) => f.name === name);
    await compareScreen(name, screen);
  };
  /** Put `screen` on whole pixels at 100 %; the engine (and with `svg`, the SVG export) against the server's native render. */
  const compareScreen = async (name, screen, { svg = false, svgLimit = 0.02, wasm8 = 0.01, wasm24 = 0.002 } = {}) => {
    await settled();
    await page.keyboard.press("Alt+1"); // the Layers tab
    await page.locator(`.layer-row[data-id="${screen.id}"]`).click();
    await page.keyboard.press("Shift+2");
    await page.keyboard.press("Shift+0"); // 100 %, the screen in view
    await page.keyboard.press("Escape");
    await page.mouse.move(c.x + 5, c.y + c.height - 5);
    // On whole device pixels, like the native image (the view's pan may be fractional: move the
    // screen by the fraction; what it draws is relative to its own corner).
    let sb = await boxOf(screen.id);
    await exec("node.translate", { ids: [screen.id], dx: Math.round(sb.x) - sb.x, dy: Math.round(sb.y) - sb.y });
    const whole = (v) => Math.abs(v - Math.round(v)) < 1e-6;
    await poll(async () => {
      sb = await boxOf(screen.id);
      return whole(sb.x) && whole(sb.y);
    }, `${name}: the screen on whole pixels at 100 %`);
    sb = { ...sb, x: Math.round(sb.x), y: Math.round(sb.y) };
    const native = await page.request.post(`${BASE}/api/files/${fileId}/export`, { data: { ids: [screen.id], format: "png", scale: 1 } });
    check(native.ok(), `${name}: the server renders it natively (POST …/export)`);
    const nativePng = await native.body();
    const compare = () =>
      page.evaluate(
        async ([b64, box, bg]) => {
          const img = new Image();
          img.src = `data:image/png;base64,${b64}`;
          await img.decode();
          const g = Object.assign(document.createElement("canvas"), { width: img.width, height: img.height }).getContext("2d");
          g.drawImage(img, 0, 0);
          // The export is transparent outside the screen's rounded corners: the canvas shows the page there.
          const want = g.getImageData(0, 0, img.width, img.height).data;
          for (let i = 0; i < want.length; i += 4) {
            const a = want[i + 3] / 255;
            for (let k = 0; k < 3; k++) want[i + k] = Math.round(want[i + k] * a + bg[k] * (1 - a));
          }
          const got = window.__vangoghTest.pixels(box.x, box.y, img.width, img.height);
          if (!got || got.width !== img.width || got.height !== img.height) return { error: `sizes: ${img.width}×${img.height} vs ${got?.width}×${got?.height}` };
          let over8 = 0;
          let over24 = 0;
          // For a look: the engine's pixels, and where they differ (yellow > 8/255, red > 24/255).
          const map = new ImageData(img.width, img.height);
          for (let i = 0; i < want.length; i += 4) {
            const d = Math.max(Math.abs(want[i] - got.data[i]), Math.abs(want[i + 1] - got.data[i + 1]), Math.abs(want[i + 2] - got.data[i + 2]));
            if (d > 8) over8++;
            if (d > 24) over24++;
            map.data.set(d > 24 ? [255, 0, 0, 255] : d > 8 ? [255, 200, 0, 255] : [want[i] / 3, want[i + 1] / 3, want[i + 2] / 3, 255], i);
          }
          const png = (data) => {
            const c = Object.assign(document.createElement("canvas"), { width: img.width, height: img.height });
            c.getContext("2d").putImageData(data, 0, 0);
            return c.toDataURL("image/png").split(",")[1];
          };
          const n = want.length / 4;
          return { over8: (over8 / n) * 100, over24: (over24 / n) * 100, n, w: img.width, h: img.height, engine: png(new ImageData(new Uint8ClampedArray(got.data), img.width, img.height)), map: png(map) };
        },
        [nativePng.toString("base64"), sb, PAGE_BG],
      );
    // Fonts reach the engine from the server as the page asks for them: give it a few frames.
    let diff;
    const ok = (d) => !d.error && d.over8 <= wasm8 * 100 && d.over24 <= wasm24 * 100;
    for (const start = Date.now(); !(diff && ok(diff)) && Date.now() - start < 8000; ) {
      diff = await compare();
      if (!ok(diff)) await page.waitForTimeout(250);
    }
    const slug = name.toLowerCase().replace(/\W+/g, "-");
    if (!diff.error) {
      writeFileSync(`${OUT}/int-skia-${slug}-native.png`, nativePng);
      writeFileSync(`${OUT}/int-skia-${slug}-engine.png`, Buffer.from(diff.engine, "base64"));
      writeFileSync(`${OUT}/int-skia-${slug}-diff.png`, Buffer.from(diff.map, "base64"));
    }
    check(ok(diff), `${name}: WASM matches native: ${diff.error ?? `${diff.over8.toFixed(3)} % > 8/255, ${diff.over24.toFixed(3)} % > 24/255 of ${diff.n} px`}`);
    if (!svg) return;
    // The SVG export (browser-side, D19), drawn by Chrome over the page colour where the canvas is.
    const markup = await page.evaluate(([ids]) => window.__vangoghTest.svg(ids), [[screen.id]]);
    writeFileSync(`${OUT}/int-skia-${name.toLowerCase().replace(/\W+/g, "-")}.svg`, markup);
    await page.evaluate(
      ([m, box, bg]) => {
        // Its own ids: in the page, the layer panel's thumbnails use the same ones (a file stands alone).
        const own = m.replaceAll('id="', 'id="t-').replaceAll("url(#", "url(#t-");
        // Parsed as the XML file it is (as HTML, a self-closing <div/> in a foreignObject swallows what follows).
        const el = Object.assign(document.createElement("div"), { id: "svg-under-test" });
        el.append(document.importNode(new DOMParser().parseFromString(own, "image/svg+xml").documentElement, true));
        Object.assign(el.style, { position: "fixed", left: `${box.x}px`, top: `${box.y}px`, zIndex: 99999, background: `rgb(${bg.join(" ")})`, lineHeight: 0, pointerEvents: "none" });
        document.body.append(el);
      },
      [markup, sb, PAGE_BG],
    );
    const shotPng = await page.screenshot({ clip: { x: sb.x, y: sb.y, width: diff.w, height: diff.h } });
    await page.evaluate(() => document.getElementById("svg-under-test")?.remove());
    const svgDiff = await page.evaluate(
      async ([want64, got64, bg]) => {
        const read = async (b64) => {
          const img = new Image();
          img.src = `data:image/png;base64,${b64}`;
          await img.decode();
          const g = Object.assign(document.createElement("canvas"), { width: img.width, height: img.height }).getContext("2d");
          g.drawImage(img, 0, 0);
          return g.getImageData(0, 0, img.width, img.height);
        };
        const [want, got] = [await read(want64), await read(got64)];
        if (want.width !== got.width || want.height !== got.height) return { error: `sizes: ${want.width}×${want.height} vs ${got.width}×${got.height}` };
        // Text within 1 px (§5): a pixel is off when no pixel within 1 px of it in the other image is close.
        const w = want.width;
        const h = want.height;
        const flat = new Uint8ClampedArray(want.data.length);
        for (let i = 0; i < want.data.length; i += 4) {
          const a = want.data[i + 3] / 255;
          for (let k = 0; k < 3; k++) flat[i + k] = Math.round(want.data[i + k] * a + bg[k] * (1 - a));
        }
        const near = (from, i, to, j) => Math.max(Math.abs(from[i] - to[j]), Math.abs(from[i + 1] - to[j + 1]), Math.abs(from[i + 2] - to[j + 2])) <= 24;
        const matched = (from, to, x, y) => {
          for (let dy = -1; dy <= 1; dy++)
            for (let dx = -1; dx <= 1; dx++) {
              const [u, v] = [x + dx, y + dy];
              if (u >= 0 && v >= 0 && u < w && v < h && near(from, (y * w + x) * 4, to, (v * w + u) * 4)) return true;
            }
          return false;
        };
        let over24 = 0;
        const map = new ImageData(w, h);
        for (let i = 0; i < want.data.length; i += 4) {
          const [x, y] = [(i / 4) % w, Math.floor(i / 4 / w)];
          const d = matched(flat, got.data, x, y) && matched(got.data, flat, x, y) ? 0 : 255;
          if (d > 24) over24++;
          map.data.set(d > 24 ? [255, 0, 0, 255] : [want.data[i] / 3, want.data[i + 1] / 3, want.data[i + 2] / 3, 255], i);
        }
        const c = Object.assign(document.createElement("canvas"), { width: want.width, height: want.height });
        c.getContext("2d").putImageData(map, 0, 0);
        return { over24: (over24 / (want.data.length / 4)) * 100, map: c.toDataURL("image/png").split(",")[1] };
      },
      [nativePng.toString("base64"), shotPng.toString("base64"), PAGE_BG],
    );
    writeFileSync(`${OUT}/int-skia-${slug}-svg.png`, shotPng);
    if (svgDiff.map) writeFileSync(`${OUT}/int-skia-${slug}-svg-diff.png`, Buffer.from(svgDiff.map, "base64"));
    check(!svgDiff.error && svgDiff.over24 <= svgLimit * 100, `${name}: the SVG export matches native: ${svgDiff.error ?? `${svgDiff.over24.toFixed(3)} % > 24/255 within 1 px (limit ${svgLimit * 100} %)`}`);
  };
  await parity("Parity", PARITY);

  // P3.8b: File ▸ Colour profile ▸ Display P3. The engine draws the stored values as they are and
  // the canvas is tagged Display P3, so the browser shows them as P3 colours (more saturated; on a
  // GPU — SwiftShader doesn't colour-manage WebGL canvases); native exports carry the profile.
  {
    const star = Object.values(await doc()).find((n) => n.name === "Rating");
    const sb = await boxOf(star.id);
    const [sx, sy] = [sb.x + sb.width / 2, sb.y + sb.height / 2];
    const raw = () => page.evaluate(([x, y]) => [...window.__vangoghTest.pixels(x, y, 1, 1).data.slice(0, 3)], [sx, sy]);
    const canvasSpace = () => page.evaluate(() => document.querySelector("canvas.canvas__skia").getContext("webgl2").drawingBufferColorSpace);
    const shown = await pixel(sx, sy);
    check(near(shown, [0xf5, 0xa6, 0x23], 3) && (await canvasSpace()) === "srgb", `sRGB: the star shows its value (${shown})`);
    const setProfile = async (name) => {
      await page.getByRole("button", { name: "Main menu" }).click();
      await page.getByRole("menuitem", { name: "File", exact: true }).click();
      await page.getByRole("menuitem", { name: "Colour profile" }).click();
      await page.getByRole("menuitemradio", { name }).click();
    };
    await setProfile("Display P3");
    await until((n) => n["0:0"].document?.colorProfile === "displayP3", "File ▸ Colour profile ▸ Display P3 sets the document's profile");
    await poll(async () => (await canvasSpace()) === "display-p3", "the canvas shows its pixels as Display P3");
    check(near(await raw(), [0xf5, 0xa6, 0x23], 2), "the engine draws the stored value as is");
    await shot(OUT, "skia-p3");
    const png = await (await page.request.post(`${BASE}/api/files/${fileId}/export`, { data: { ids: [star.id], format: "png" } })).body();
    check(png.includes(Buffer.from("iCCP")), "a native PNG export carries the Display P3 profile");
    await setProfile("sRGB");
    await until((n) => (n["0:0"].document?.colorProfile ?? "srgb") === "srgb", "…and back to sRGB");
    await poll(async () => (await canvasSpace()) === "srgb" && near(await pixel(sx, sy), shown, 3), "the canvas shows sRGB again");
  }
  // P3.6b: the user's fonts and other scripts, fetched by the engine from the server (an installed
  // family, and fallbacks for Arabic, Hebrew, Devanagari, CJK and emoji).
  const catalog = (await (await page.request.get(`${BASE}/api/fonts`)).json()).families;
  const families = catalog.filter((f) => !f.bundled).map((f) => f.family);
  const family = ["DejaVu Serif", "Noto Serif", "Liberation Serif", "Noto Sans"].find((f) => families.includes(f)) ?? families[0];
  check(!!family, `an installed family to draw with (${family})`);
  await parity("Scripts", SCRIPTS(family));

  // A rescan alone must invalidate both missing and previously supplied faces.
  // Change only this tab's font responses, never the host's font installation.
  {
    await exec("markup.apply", { markup: `
      <Screen name="Rescan" device="custom" x=-2000 y=0 w=320 h=120 fill="#FFFFFF">
        <Text name="Sample" x=8 y=8 size=24 font="TestRescan">Illiwi 01:23 code 000</Text>
        <Text name="Still absent" x=8 y=64 size=20 font="TestAbsent">Other font</Text>
      </Screen>` });
    const nodes = await until((n) => byKind(n, "frame").some((f) => f.name === "Rescan"), "the rescan fixture");
    const screen = byKind(nodes, "frame").find((f) => f.name === "Rescan");
    const sample = byKind(nodes, "text").find((n) => n.parent === screen.id && n.name === "Sample");
    const other = byKind(nodes, "text").find((n) => n.parent === screen.id && n.name === "Still absent");
    await boxOf(sample.id); // REST can see the fixture before the editor's socket delivers it.
    await page.evaluate((id) => window.__vangoghTest.show([id], 1), screen.id);
    await frames(2);
    const bounds = await boxOf(screen.id);
    check(bounds.x >= c.x && bounds.x + bounds.width <= c.x + c.width
      && bounds.y >= c.y && bounds.y + bounds.height <= c.y + c.height, "the rescan crop is on the canvas");
    const pixels = async () => Buffer.from(await page.evaluate(async (id) => {
      const h = window.__vangoghTest;
      const box = h.screenRect(id);
      const { data } = h.pixels(box.x, box.y, 320, 48);
      return [...new Uint8Array(await crypto.subtle.digest("SHA-256", new Uint8Array(data)))];
    }, screen.id));
    const fallback = await pixels();
    const files = { installed: "JetBrainsMono.ttf", replaced: "InstrumentSans.ttf" };
    const aliases = ["TestRescan", "TestEditing"].map((family) => ({ family, styles: [], bundled: false, managed: true }));
    let revision;
    await page.route("**/api/fonts/rescan", (route) => route.fulfill({ json: {
      revision, families: files[revision] ? [...catalog, ...aliases] : catalog,
    } }));
    const fileRoute = "**/api/fonts/file?family={TestRescan,TestEditing}&*";
    const downloads = [];
    await page.route(fileRoute, (route) => {
      const params = new URL(route.request().url()).searchParams;
      const file = params.get("family") === "TestEditing" ? files.replaced : files[params.get("revision")];
      downloads.push([params.get("family"), params.get("revision")].join("/"));
      return route.fulfill({ contentType: "font/sfnt", headers: { "x-font-managed": "true" },
        body: readFileSync(new URL(`../../../fixtures/ds/fonts/${file}`, import.meta.url)) });
    });
    await page.getByRole("button", { name: "2 missing fonts" }).click();
    const rescan = page.getByRole("button", { name: "Rescan fonts" });
    revision = "installed";
    await rescan.click();
    await poll(async () => !(await pixels()).equals(fallback), "rescan replaces fallback pixels without an edit");
    const installed = await pixels();
    // The alias does not exist on this computer. Editing should keep the same
    // monospace advances instead of quietly switching back to the fallback.
    await page.getByRole("button", { name: "Cancel" }).click();
    const b = await boxOf(sample.id);
    const start = await boxOf(other.id);
    await page.mouse.dblclick(start.x + 12, start.y + start.height / 2);
    const editor = page.locator(".cv-text-editor");
    await editor.waitFor();
    await page.mouse.click(b.x + 12, b.y + b.height / 2);
    await poll(async () => (await editor.innerText()) === sample.text.characters, "one press moves the active edit to another layer");
    const monospace = () => editor.evaluate((el) => {
      const text = document.createTreeWalker(el, NodeFilter.SHOW_TEXT).nextNode();
      const width = (i) => {
        const range = new Range();
        range.setStart(text, i);
        range.setEnd(text, i + 1);
        return range.getBoundingClientRect().width;
      };
      return width(3) > 0 && Math.abs(width(3) - width(4)) < 0.1; // “i” and “w”
    });
    check(await monospace(), "editing keeps the registered alias in the text editor");
    check(downloads.join() === "TestRescan/installed", "unused managed aliases stay unloaded");
    await page.keyboard.press("Control+a");
    await page.getByRole("button", { name: /^Font:/ }).click();
    await page.getByRole("combobox", { name: "Search fonts" }).fill("TestEditing");
    await page.keyboard.press("Enter");
    await poll(async () => await page.evaluate(() => [...document.fonts].some((f) => f.family === "TestEditing")) && !(await monospace()),
      "choosing a new family changes glyph advances before commit");
    check(JSON.stringify((await doc())[sample.id].text) === JSON.stringify(sample.text), "choosing the family has not committed the session");
    await page.keyboard.press("Control+z");
    await poll(monospace, "undo in the editor restores the original face");
    await page.keyboard.press("Control+Shift+z");
    await poll(async () => !(await monospace()), "redo in the editor restores the chosen family");
    await page.keyboard.press("Control+z");
    await poll(monospace, "the edit can end without changing the document");
    await page.keyboard.press("Escape");
    await editor.waitFor({ state: "detached" });
    await page.getByRole("button", { name: "1 missing font" }).click();
    revision = "replaced";
    await rescan.click();
    await poll(async () => {
      const now = await pixels();
      return !now.equals(installed) && !now.equals(fallback);
    }, "the same family's new bytes replace its old outlines");
    revision = "removed";
    await rescan.click();
    await poll(async () => (await pixels()).equals(fallback), "removal restores the original fallback pixels");
    check(await page.evaluate(() => ![...document.fonts].some((f) => f.family === "TestRescan" || f.family === "TestEditing")),
      "the text editor drops the removed alias");
    check(downloads.join() === "TestRescan/installed,TestEditing/installed,TestRescan/replaced", "the canvas and editor share each font download");
    check((await doc())[sample.id].text.fontFamily === "TestRescan", "rescanning preserves the requested family");
    await page.getByRole("button", { name: "Replace TestAbsent with: Choose font" }).click();
    await page.getByRole("listbox", { name: "Fonts" }).getByRole("option").first().click();
    await page.getByRole("button", { name: "Replace selected" }).click();
    await until((n) => n[other.id].text.fontFamily === catalog[0].family && n[sample.id].text.fontFamily === "TestRescan",
      "only explicitly selected families change");
    await page.keyboard.press("Control+z");
    await until((n) => n[other.id].text.fontFamily === "TestAbsent", "one undo restores the selected family");
    await page.unroute(fileRoute);
    await page.unroute("**/api/fonts/rescan");
  }

  // P3.X1: the reference designs (crates/vangogh-render/tests/reference/*.vangogh), each imported as a
  // file and opened: the engine and the SVG export against the server's native render (§5).
  {
    const refDir = new URL("../../../crates/vangogh-render/tests/reference/", import.meta.url);
    const tolerances = JSON.parse(readFileSync(new URL("tolerances.json", refDir), "utf8"));
    const own = fileId;
    const designs = ["vectors", "booleans", "masks", "gradients", "images", "effects", "blend", "text", "strokes", "autolayout"];
    for (const name of designs) {
      const res = await page.request.post(`${BASE}/api/projects/${project.id}/files/import?name=${encodeURIComponent(`Reference ${name}`)}`, {
        headers: { "content-type": "application/json" },
        data: readFileSync(new URL(`${name}.vangogh`, refDir)),
      });
      check(res.ok(), `${name}: the .vangogh imports`);
      fileId = (await res.json()).id;
      await page.goto(`${BASE}/files/${fileId}`);
      await page.locator(".canvas__skia").waitFor();
      const nodes = await until((n) => byKind(n, "frame").length > 0, `${name}: the design opens`);
      const pageId = Object.values(nodes).find((x) => x.kind === "page").id;
      const screen = byKind(nodes, "frame").find((f) => f.parent === pageId);
      const t = tolerances[name] ?? {};
      await compareScreen(`Reference ${name}`, screen, { svg: true, svgLimit: t.svg ?? 0.02, wasm8: t.wasm8 ?? 0.01, wasm24: t.wasm24 ?? 0.002 });
    }
    fileId = own;
  }

  // Without WebGL 2 there's no canvas (D20: no other renderer): the canvas area says why and what to do.
  const page2 = await browser.contexts()[0].newPage();
  await page2.addInitScript(() => {
    const get = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (type, ...rest) {
      return type === "webgl2" ? null : get.call(this, type, ...rest);
    };
  });
  await page2.goto(`${BASE}/files/${fileId}`);
  const notice = page2.getByRole("alert").filter({ hasText: "This browser can't draw the canvas" });
  await notice.waitFor();
  check(await notice.getByText("hardware acceleration").isVisible(), "without WebGL 2 the canvas area explains what to do");
  check(await notice.getByRole("button", { name: "Reload" }).isVisible(), "…with a Reload button");
  check((await page2.locator(".canvas__skia").count()) === 0 && (await page2.locator("[data-handle], .cv-outline").count()) === 0, "…and no canvas or overlays under it");
  await page2.close();

  if (errors.length) throw new Error(`console errors:\n${errors.join("\n")}`);
  console.log("\nSKIA PASSED");
} catch (err) {
  console.error(err);
  await page.screenshot({ path: `${OUT}/int-skia-failure.png` }).catch(() => {});
  process.exitCode = 1;
} finally {
  await browser.close();
}
