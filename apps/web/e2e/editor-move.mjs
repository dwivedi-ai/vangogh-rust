// Moving layers: smart guides + snapping, dropping into another frame, Alt-drag duplicate — each
// one undo step. Needs a running vangogh-server + `pnpm dev:web`.   node apps/web/e2e/editor-move.mjs [screenshot-dir]

import { BASE, center, helpers, launch, syncCommands } from "./lib.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch();
page.setDefaultTimeout(30_000);
let fileId = "";
const { check, doc, until, poll, frames, settled, boxOf, shot, colorAt, viewport, selectedIds, holdTimers } = helpers(page, () => fileId);

async function seed(id) {
  const { ws, exec } = await syncCommands(id, page);
  const a = (await exec("frame.create", { device: "phone", name: "A" })).select[0];
  const b = (await exec("frame.create", { device: "phone", name: "B", x: 600 })).select[0];
  await exec("node.setFill", { ids: [a, b], color: "#FFFFFF" });
  const r1 = (await exec("shape.createRectangle", { parent: a, x: 20, y: 20, w: 120, h: 60, name: "R1" })).select[0];
  const r2 = (await exec("shape.createRectangle", { parent: a, x: 200, y: 300, w: 60, h: 60, name: "R2" })).select[0];
  await exec("node.setFill", { ids: [r1], color: "#1473E6" });
  await exec("node.setFill", { ids: [r2], color: "#2D9D78" });
  // A 6×6 dot for the small-selection check (UF2.10); an ellipse, so the rectangle counts below stay.
  const dot = (await exec("shape.createEllipse", { parent: b, x: 180, y: 300, w: 6, h: 6, name: "Dot" })).select[0];
  await exec("node.setFill", { ids: [dot], color: "#D7373F" });
  ws.close();
  return { a, b, r1, r2, dot };
}

const drag = async (from, to, { alt = false, shift = false, mid } = {}) => {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  if (alt) await page.keyboard.down("Alt");
  if (shift) await page.keyboard.down("Shift");
  const steps = 12;
  for (let i = 1; i <= steps; i++) await page.mouse.move(from.x + ((to.x - from.x) * i) / steps, from.y + ((to.y - from.y) * i) / steps);
  if (mid) await mid();
  await page.mouse.up();
  if (alt) await page.keyboard.up("Alt");
  if (shift) await page.keyboard.up("Shift");
};

try {
  const project = await (await page.request.post(`${BASE}/api/projects`, { data: { name: `Move ${Date.now() % 100000}` } })).json();
  const file = await (await page.request.post(`${BASE}/api/projects/${project.id}/files`, { data: { name: "Move" } })).json();
  fileId = file.id;
  const ids = await seed(fileId);
  await page.goto(`${BASE}/files/${fileId}`);
  await page.getByText("Saved", { exact: true }).waitFor();
  await page.keyboard.press("Shift+1");
  await frames();
  const zoom = parseInt(await page.locator(".topbar__zoom").innerText(), 10) / 100;

  // 1. Smart guides: drag R2 so its left edge comes within ~2 screen px of R1's → it snaps.
  const b1 = await boxOf(ids.r1);
  const b2 = await boxOf(ids.r2);
  const start = center(b2);
  const target = { x: start.x + (b1.x - b2.x) + 2, y: start.y - 60 * zoom };
  let guides = 0;
  await drag(start, target, {
    mid: async () => {
      guides = await page.locator(".cv-guide").count();
      await shot(OUT, "move-01-guides");
    },
  });
  check(guides > 0, "a red smart guide shows while the edges line up");
  await until((n) => n[ids.r2].transform.e === 20, "R2 snaps to R1's left edge (x = 20)");
  check(await page.locator(".cv-guide").count() === 0, "guides disappear on release");

  // 2. Drop into another frame: R2 → screen B, one undo step back.
  const bB = await boxOf(ids.b);
  const from = center(await boxOf(ids.r2));
  await drag(from, { x: bB.x + 120 * zoom, y: bB.y + 200 * zoom }, {
    mid: async () => {
      check(await page.locator(".cv-outline[data-kind='drop']").count() === 1, "the frame under the pointer is highlighted as the drop target");
      await shot(OUT, "move-02-drop");
    },
  });
  const nodes = await until((n) => n[ids.r2].parent === ids.b, "dropping R2 on screen B moves it into B");
  check(Math.abs(nodes[ids.r2].transform.e - 120 + 30) < 2, "R2 lands where it was dropped (local to B)");
  await page.keyboard.press("Control+z");
  await until((n) => n[ids.r2].parent === ids.a && n[ids.r2].transform.e === 20, "⌘Z puts R2 back in A in one step");

  // 3. Alt-drag duplicates: the original stays, the copy lands at the drop point and is selected.
  const c1 = center(await boxOf(ids.r1));
  await drag(c1, { x: c1.x, y: c1.y + 150 * zoom }, {
    alt: true,
    mid: async () => {
      // R1's blue stays where it was: the preview's copy (the original follows the pointer).
      const left = await colorAt(c1.x, c1.y);
      check(!!left && Math.abs(left[0] - 20) <= 8 && Math.abs(left[1] - 115) <= 8 && Math.abs(left[2] - 230) <= 8, `Alt-drag previews a copy left in place (${left})`);
      await shot(OUT, "move-03-alt");
    },
  });
  const dup = await until((n) => Object.values(n).filter((x) => x.kind === "rectangle").length === 3, "Alt-drag creates a copy");
  const copy = Object.values(dup).find((x) => x.kind === "rectangle" && x.id !== ids.r1 && x.id !== ids.r2);
  // (The test steers with the rounded zoom label, so allow a pixel or two.)
  check(dup[ids.r1].transform.f === 20 && Math.abs(copy.transform.f - 170) <= 2, `the original stays; the copy is 150 px lower (got ${dup[ids.r1].transform.f}, ${copy.transform.f})`);
  await page.waitForFunction((id) => document.querySelector(`.layer-row[data-selected][data-id="${id}"]`) || true, copy.id);
  await page.keyboard.press("Control+z");
  await until((n) => Object.values(n).filter((x) => x.kind === "rectangle").length === 2, "⌘Z removes the copy in one step");

  // 4. Layers panel drag and drop: reorder within A, then drop into B (each one undo step).
  await page.getByRole("button", { name: "Layers" }).click();
  for (const id of [ids.a, ids.b]) {
    const row = page.locator(`.layer-row[data-id="${id}"]`);
    if ((await row.getAttribute("aria-expanded")) === "false") await row.locator(".layer-row__twisty").click();
  }
  const rowBox = async (id) => page.locator(`.layer-row[data-id="${id}"]`).boundingBox();
  const order = (n) => Object.values(n).filter((x) => x.parent === ids.a).sort((p, q) => (p.index < q.index ? -1 : 1)).map((x) => x.id);
  // Rows are topmost first: R2 is above R1. Drag R1 onto R2's upper half → R1 on top.
  const r1Row = await rowBox(ids.r1);
  const r2Row = await rowBox(ids.r2);
  await drag({ x: r1Row.x + 80, y: r1Row.y + r1Row.height / 2 }, { x: r2Row.x + 80, y: r2Row.y + 4 }, {
    mid: async () => {
      check(await page.locator(`.layer-row[data-id="${ids.r2}"][data-drop="above"]`).count() === 1, "a drop line shows above the target row");
      await shot(OUT, "move-04-layers-drag");
    },
  });
  await until((n) => order(n).at(-1) === ids.r1, "dragging R1 above R2 in the layers panel reorders them");
  const bRow = await rowBox(ids.b);
  const r2Now = await rowBox(ids.r2);
  await drag({ x: r2Now.x + 80, y: r2Now.y + r2Now.height / 2 }, { x: bRow.x + 80, y: bRow.y + bRow.height / 2 });
  await until((n) => n[ids.r2].parent === ids.b, "dropping R2 onto screen B's row moves it into B");
  await page.keyboard.press("Control+z");
  await until((n) => n[ids.r2].parent === ids.a, "⌘Z undoes the layer drop in one step");

  // 5. Copy / paste / cut (system clipboard events): ⌘C R1, select screen B, ⌘V → pasted into B.
  await page.locator("[data-canvas-root]").click({ position: { x: 30, y: 600 } });
  await page.keyboard.press("Escape");
  const r1c = center(await boxOf(ids.r1));
  await page.keyboard.down("Control");
  await page.mouse.click(r1c.x, r1c.y);
  await page.keyboard.up("Control");
  await page.keyboard.press("Control+c");
  await page.locator(`.layer-row[data-id="${ids.b}"]`).click();
  await page.keyboard.press("Control+v");
  let nodes2 = await until((n) => Object.values(n).some((x) => x.kind === "rectangle" && x.parent === ids.b), "⌘C then ⌘V with screen B selected pastes R1 into B");
  const pasted = Object.values(nodes2).find((x) => x.kind === "rectangle" && x.parent === ids.b);
  // Figma: the same place within B as R1 had within A (it fits), with R1's size (UF2.1).
  const r1n = nodes2[ids.r1];
  check(pasted.id !== ids.r1 && pasted.size.w === 120 && Math.abs(pasted.transform.e - r1n.transform.e) <= 1 && Math.abs(pasted.transform.f - r1n.transform.f) <= 1, "the copy sits at R1's place within B, with R1's size");
  await page.keyboard.press("Control+z");
  await until((n) => !Object.values(n).some((x) => x.kind === "rectangle" && x.parent === ids.b), "⌘Z removes the paste in one step");
  // Cut removes, paste brings it back (as a new layer) in its original parent.
  await page.locator(`.layer-row[data-id="${ids.r2}"]`).click();
  await page.keyboard.press("Control+x");
  nodes2 = await until((n) => !n[ids.r2], "⌘X cuts R2");
  await page.keyboard.press("Control+v");
  await until((n) => Object.values(n).filter((x) => x.kind === "rectangle" && x.parent === ids.a).length === 2, "⌘V pastes the cut layer back into A");

  // 6. Rotation: drag a rotate zone outside a corner (Shift → 15° steps), and the panel field.
  const rot = (t) => Math.round((-Math.atan2(t.b, t.a) * 180) / Math.PI);
  await settled(); // let the paste's own selection land first
  await page.locator(`.layer-row[data-id="${ids.r1}"]`).click();
  await page.locator(`.layer-row[data-id="${ids.r1}"][data-selected]`).waitFor();
  const rr = await boxOf(ids.r1);
  const c0 = { x: rr.x + rr.width / 2, y: rr.y + rr.height / 2 };
  const corner = { x: rr.x + rr.width + 9, y: rr.y - 9 }; // just outside the top-right corner
  await page.keyboard.down("Shift");
  await drag(corner, { x: c0.x + (corner.y - c0.y), y: c0.y - (corner.x - c0.x) }, {
    mid: async () => {
      check((await page.locator(".cv-size", { hasText: "°" }).count()) === 1, "a live angle readout follows the pointer");
      await shot(OUT, "move-05-rotate");
    },
  });
  await page.keyboard.up("Shift");
  let rn = await until((n) => rot(n[ids.r1].transform) !== 0, "dragging a rotate zone rotates the layer");
  check(Math.abs(rot(rn[ids.r1].transform)) % 15 === 0, `Shift snaps to 15° steps (got ${rot(rn[ids.r1].transform)}°)`);
  await page.keyboard.press("Control+z");
  await until((n) => rot(n[ids.r1].transform) === 0, "⌘Z undoes the rotation");
  // (That ⌘Z also undid selecting r1, which the rotation took in: UF2.24, D21. Select it again.)
  await page.locator(`.layer-row[data-id="${ids.r1}"]`).click();
  await page.locator(`.layer-row[data-id="${ids.r1}"][data-selected]`).waitFor();
  // Esc mid-rotate (H1 W4): the preview and the readout go, nothing is committed.
  const t0 = JSON.stringify((await doc())[ids.r1].transform);
  await page.mouse.move(corner.x, corner.y);
  await page.mouse.down();
  await page.mouse.move(c0.x + (corner.y - c0.y), c0.y - (corner.x - c0.x), { steps: 6 });
  check((await page.locator(".cv-size", { hasText: "°" }).count()) === 1, "rotating again shows the readout");
  await page.keyboard.press("Escape");
  await page.locator(".cv-size", { hasText: "°" }).waitFor({ state: "detached" });
  const rEsc = await boxOf(ids.r1);
  check(Math.abs(rEsc.width - rr.width) < 1 && Math.abs(rEsc.height - rr.height) < 1, `Esc mid-rotate drops the readout and the preview (${Math.round(rEsc.width)}×${Math.round(rEsc.height)})`);
  await page.mouse.up();
  await settled();
  check(JSON.stringify((await doc())[ids.r1].transform) === t0, "…and releasing afterwards commits nothing");
  const field = page.getByLabel("Rotation", { exact: true });
  await field.fill("30");
  await field.press("Enter");
  rn = await until((n) => rot(n[ids.r1].transform) === 30, "typing 30 in the Rotation field rotates the layer 30° (counter-clockwise)");
  // Out of the panel without clicking the canvas (a click there changes the selection: an undo step, UF2.24).
  await page.evaluate(() => document.activeElement?.blur?.());
  await page.keyboard.press("Control+z");
  await until((n) => rot(n[ids.r1].transform) === 0, "⌘Z undoes the field rotation");

  // 6b. Multi-selection resize: select R1 + the pasted R2, drag the group's bottom-right handle.
  const kids = Object.values(await doc()).filter((x) => x.kind === "rectangle" && x.parent === ids.a).map((x) => x.id);
  await page.locator(`.layer-row[data-id="${kids[0]}"]`).click();
  await page.locator(`.layer-row[data-id="${kids[1]}"]`).click({ modifiers: ["Shift"] });
  const before2 = await doc();
  const handle = page.locator('.cv-handles [data-handle="se"] .cv-hit').last();
  const hb = await handle.boundingBox();
  await drag({ x: hb.x + hb.width / 2, y: hb.y + hb.height / 2 }, { x: hb.x + hb.width / 2 + 60, y: hb.y + hb.height / 2 + 30 });
  const after2 = await until((n) => kids.every((k) => n[k].size.w > before2[k].size.w), "dragging the group handle resizes every selected layer");
  check(kids.every((k) => Math.abs(after2[k].size.w / before2[k].size.w - after2[kids[0]].size.w / before2[kids[0]].size.w) < 0.05), "all layers scale by the same factor");
  await page.keyboard.press("Control+z");
  await until((n) => kids.every((k) => n[k].size.w === before2[k].size.w), "⌘Z undoes the group resize in one step");

  // 7. Export: PNG (2x, pixels checked) and SVG of screen A from the Export section.
  await page.locator(`.layer-row[data-id="${ids.a}"]`).click();
  await page.getByRole("button", { name: "Add export setting" }).click();
  await page.getByRole("button", { name: /^Scale: / }).click();
  await page.getByRole("menuitemradio", { name: "2x" }).click();
  let [dl] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Export A" }).click()]);
  check(dl.suggestedFilename() === "A@2x.png", `PNG export is named like Figma (${dl.suggestedFilename()})`);
  const png = await (await import("node:fs/promises")).readFile(await dl.path());
  check(png.subarray(1, 4).toString() === "PNG" && png.readUInt32BE(16) === 786 && png.readUInt32BE(20) === 1704, "the PNG is the screen at 2x (786 × 1704)");
  // Drawn natively by the server (P1.8.3) from the live document: R1 (its current place in A) is there.
  const r1Now = (await doc())[ids.r1];
  const { a: ta, b: tb, c: tc, d: td, e: te, f: tf } = r1Now.transform;
  const r1Mid = [2 * (te + (ta * r1Now.size.w + tc * r1Now.size.h) / 2), 2 * (tf + (tb * r1Now.size.w + td * r1Now.size.h) / 2)].map(Math.round);
  const [pixel, inR1] = await page.evaluate(
    async ([b64, pts]) => {
      const img = new Image();
      img.src = `data:image/png;base64,${b64}`;
      await img.decode();
      const c = document.createElement("canvas");
      c.width = img.width;
      c.height = img.height;
      const ctx = c.getContext("2d");
      ctx.drawImage(img, 0, 0);
      return pts.map(([x, y]) => [...ctx.getImageData(x, y, 1, 1).data]);
    },
    [png.toString("base64"), [[2, 2], r1Mid]],
  );
  check(pixel[0] > 240 && pixel[1] > 240 && pixel[2] > 240 && pixel[3] === 255, `the screen's white fill is in the PNG (${pixel})`);
  check(Math.abs(inR1[0] - 20) < 6 && Math.abs(inR1[1] - 115) < 6 && Math.abs(inR1[2] - 230) < 6, `R1's blue is in the PNG where the canvas draws it (${inR1} at ${r1Mid})`);
  // Settings are saved on the layer (one undo step each) and the suffix goes into the name.
  await until((n) => n[ids.a].exports?.[0]?.scale === 2 && n[ids.a].exports[0].format === "png", "the export setting is saved on the screen (2x PNG)");
  await page.getByLabel("Suffix").fill("-dark");
  await page.getByLabel("Suffix").press("Enter");
  await until((n) => n[ids.a].exports?.[0]?.suffix === "-dark", "the suffix is saved with the setting");
  [dl] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Export A" }).click()]);
  check(dl.suggestedFilename() === "A-dark@2x.png", `the suffix goes before the scale (${dl.suggestedFilename()})`);
  await page.getByLabel("Suffix").fill("");
  await page.getByLabel("Suffix").press("Enter");
  await until((n) => n[ids.a].exports?.[0]?.suffix === "", "clearing the suffix saves too");
  await page.getByRole("button", { name: /^Format: / }).click();
  await page.getByRole("menuitemradio", { name: "SVG" }).click();
  [dl] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Export A" }).click()]);
  const svg = (await (await import("node:fs/promises")).readFile(await dl.path())).toString();
  check(dl.suggestedFilename() === "A.svg" && svg.startsWith("<svg") && svg.includes("rgb(20 115 230)"), `SVG export contains the layers (R1's blue; colours: ${[...new Set(svg.match(/rgb\([^)]*\)/g) ?? [])].join(", ")})`);
  await page.getByRole("button", { name: /^Format: / }).click();
  await page.getByRole("menuitemradio", { name: "PDF" }).click();
  [dl] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Export A" }).click()]);
  const pdf = (await (await import("node:fs/promises")).readFile(await dl.path())).toString("latin1");
  check(dl.suggestedFilename() === "A.pdf" && pdf.startsWith("%PDF-") && pdf.includes("/Count 1"), "PDF export: a one-page vector PDF from the server");
  // Batch export (⇧⌘E): every layer with settings; two files → one zip.
  await page.getByRole("button", { name: "Add export setting" }).click();
  await until((n) => n[ids.a].exports?.length === 2, "a second export setting");
  await page.getByRole("button", { name: /^Format: / }).nth(1).click();
  await page.getByRole("menuitemradio", { name: "PNG" }).click();
  await until((n) => n[ids.a].exports?.[1]?.format === "png", "the second setting is a PNG");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+Shift+e");
  const dialog = page.getByRole("dialog", { name: "Export" });
  await dialog.waitFor();
  check((await dialog.getByRole("checkbox", { name: "Export A" }).isChecked()) === true, "the Export dialog lists screen A, checked");
  [dl] = await Promise.all([page.waitForEvent("download"), dialog.getByRole("button", { name: "Export 2 files" }).click()]);
  const zipPath = await dl.path();
  const { execFileSync } = await import("node:child_process");
  const listing = execFileSync("unzip", ["-l", zipPath]).toString();
  check(dl.suggestedFilename().endsWith(".zip") && listing.includes("A.pdf") && /A(@2x)?\.png/.test(listing), `batch export downloads one zip with both files (${dl.suggestedFilename()}: ${listing})`);
  execFileSync("unzip", ["-tq", zipPath]);
  check(true, "the zip passes unzip -t");

  // 8. Line (L) and Arrow (⇧L): draw, Shift snaps to 45°, drag an end, set caps in the panel.
  // The exports' notifications stack over the canvas for a few seconds: draw once they're gone.
  await page.waitForFunction(() => !document.querySelector(".bui-toast"));
  await page.locator("[data-canvas-root]").click({ position: { x: 30, y: 600 } });
  await page.keyboard.press("Escape");
  const bb = await boxOf(ids.b);
  await page.keyboard.press("l");
  await drag({ x: bb.x + 40, y: bb.y + 400 }, { x: bb.x + 200, y: bb.y + 408 }, { shift: true });
  let ln = await until((n) => Object.values(n).some((x) => x.kind === "line"), "the Line tool draws a line");
  let line = Object.values(ln).find((x) => x.kind === "line");
  check(line.parent === ids.b && Math.abs(line.transform.b) < 1e-9 && line.strokes.length === 1, "Shift snaps the line to horizontal, inside the screen, with a 1px stroke");
  await page.keyboard.press("Shift+L");
  await drag({ x: bb.x + 40, y: bb.y + 450 }, { x: bb.x + 140, y: bb.y + 550 });
  ln = await until((n) => Object.values(n).some((x) => x.kind === "line" && x.line?.endCap === "arrow"), "⇧L draws an arrow");
  const arrow = Object.values(ln).find((x) => x.kind === "line" && x.line?.endCap === "arrow");
  check(arrow.name.startsWith("Arrow") && arrow.size.h === 0, "the arrow is a line named Arrow");
  // Drag the arrow's end handle.
  const endHandle = page.locator('[data-line-end="end"] .cv-hit');
  const eb = await endHandle.boundingBox();
  await drag({ x: eb.x + eb.width / 2, y: eb.y + eb.height / 2 }, { x: eb.x + eb.width / 2 + 60, y: eb.y + eb.height / 2 });
  const moved = await until((n) => n[arrow.id].size.w > arrow.size.w + 20, "dragging the end handle moves the arrow's end");
  const startOf = (x) => [Math.round(x.transform.e), Math.round(x.transform.f)];
  const endOf = (x) => [Math.round(x.transform.e + x.transform.a * x.size.w), Math.round(x.transform.f + x.transform.b * x.size.w)];
  check(JSON.stringify(startOf(moved[arrow.id])) === JSON.stringify(startOf(arrow)), `the start stays put (${startOf(arrow)} → ${startOf(moved[arrow.id])}; end ${endOf(arrow)} → ${endOf(moved[arrow.id])})`);
  // Esc mid-drag of a line end (H1 W4): the preview goes and nothing is committed.
  const lineBox = await boxOf(arrow.id);
  const eb2 = await endHandle.boundingBox();
  await page.mouse.move(eb2.x + eb2.width / 2, eb2.y + eb2.height / 2);
  await page.mouse.down();
  await page.mouse.move(eb2.x + eb2.width / 2 + 80, eb2.y + eb2.height / 2 + 60, { steps: 6 });
  check((await boxOf(arrow.id)).width > lineBox.width + 40, "dragging a line end previews the new end");
  await page.keyboard.press("Escape");
  await poll(async () => {
    const b = await boxOf(arrow.id);
    return Math.abs(b.width - lineBox.width) < 1 && Math.abs(b.height - lineBox.height) < 1;
  }, "Esc mid-drag puts the line end back");
  await page.mouse.up();
  await settled();
  check(JSON.stringify((await doc())[arrow.id].transform) === JSON.stringify(moved[arrow.id].transform) && (await doc())[arrow.id].size.w === moved[arrow.id].size.w, "…and releasing afterwards commits nothing");
  await page.getByRole("button", { name: /^Line start: / }).click();
  await page.getByRole("menuitemradio", { name: "Line arrow" }).click();
  await until((n) => n[arrow.id].line.startCap === "arrow", "the Line section sets an arrowhead at the start");
  await shot(OUT, "move-06-lines");

  // 9. Alt shows red distance lines: to the parent screen, then to a hovered sibling.
  await page.locator(`.layer-row[data-id="${ids.r1}"]`).click();
  const canvasBox = await page.locator("[data-canvas-root]").boundingBox();
  await page.mouse.move(canvasBox.x + 20, canvasBox.y + 700);
  await page.keyboard.down("Alt");
  await page.locator(".cv-redlabel").first().waitFor();
  const parentLabels = await page.locator(".cv-redlabel").allInnerTexts();
  check(parentLabels.length === 4 && parentLabels.includes("20"), `Alt measures to the parent screen on all four sides (${parentLabels.join(", ")})`);
  const sib = Object.values(await doc()).find((x) => x.kind === "rectangle" && x.parent === ids.a && x.id !== ids.r1);
  const sb2 = await boxOf(sib.id);
  await page.mouse.move(sb2.x + sb2.width / 2, sb2.y + sb2.height / 2);
  await page.waitForFunction(() => document.querySelectorAll(".cv-redlabel").length < 4);
  await shot(OUT, "move-07-measure");
  const sibLabels = await page.locator(".cv-redlabel").allInnerTexts();
  check(sibLabels.length >= 1 && sibLabels.length <= 2, `hovering a sibling with Alt measures the gap to it (${sibLabels.join(", ")})`);
  await page.keyboard.up("Alt");
  await page.locator(".cv-redlabel").first().waitFor({ state: "detached" });

  // P1.2.5: zoomed out, a small selected layer still moves from its middle (its handles don't cover it).
  const r1Before = (await doc())[ids.r1];
  // ≤ 16 px wide: the old centered corner squares (14 px) covered all of it.
  for (let i = 0; i < 16 && (await boxOf(ids.r1)).width > 16; i++) {
    await page.keyboard.press("Control+Minus");
    await frames();
  }
  const small = await boxOf(ids.r1);
  check(small.width <= 16 && small.width >= 6, `R1 is ${Math.round(small.width)}×${Math.round(small.height)} px on screen`);
  await page.keyboard.down("Control");
  await page.mouse.click(small.x + small.width / 2, small.y + small.height / 2);
  await page.keyboard.up("Control");
  await poll(() => page.locator('.cv-outline[data-kind="selection"]').count(), "the small layer is selected");
  const mid = { x: small.x + small.width / 2, y: small.y + small.height / 2 };
  await drag(mid, { x: mid.x + 6, y: mid.y });
  const tiny = (await until((n) => n[ids.r1].transform.e > r1Before.transform.e + 20, "dragging its middle moves it"))[ids.r1];
  check(tiny.size.w === r1Before.size.w && tiny.size.h === r1Before.size.h, "…without resizing it");
  await shot(OUT, "move-08-small");

  // UF2.10: at 59% a 6×6 layer is 3.5 px on screen. Selected, dragging its middle moves it and
  // never resizes it (the visible corner squares cover it; they must not grab).
  // Frame B fills the view (click its empty body, ⇧2), ⌘-click the dot, ⇧2 centres it, ⌘0 = 100%,
  // then ⌘-wheel out to 59% around it: exp(-211 × 0.0025) = 0.59.
  await page.keyboard.press("Escape");
  await page.keyboard.press("Alt+1"); // Layers (shows the selected row)
  await page.keyboard.press("Shift+1");
  await frames();
  {
    const before = (await doc())[ids.dot];
    const fb = await boxOf(ids.b);
    await page.mouse.click(fb.x + fb.width * 0.5, fb.y + fb.height * 0.85);
    await page.keyboard.press("Shift+2");
    await frames();
    const d0 = await boxOf(ids.dot);
    await page.keyboard.down("Control");
    await page.mouse.click(center(d0).x, center(d0).y);
    await page.keyboard.up("Control");
    await poll(async () => (await page.locator(".layer-row[data-selected]").getAttribute("data-id")) === ids.dot, "the dot is selected");
    await page.keyboard.press("Shift+2");
    await frames();
    await page.keyboard.press("Control+0");
    await page.getByRole("button", { name: "Zoom 100%" }).waitFor();
    let dot = await boxOf(ids.dot);
    await page.mouse.move(center(dot).x, center(dot).y);
    await page.keyboard.down("Control");
    await page.mouse.wheel(0, 211);
    await page.keyboard.up("Control");
    await page.getByRole("button", { name: "Zoom 59%" }).waitFor();
    await frames();
    dot = await boxOf(ids.dot);
    check(dot.width > 3 && dot.width < 4, `at 59% the 6×6 dot is ${dot.width.toFixed(1)} px on screen`);
    await poll(() => page.locator('.cv-outline[data-kind="selection"]').count(), "it is still selected");
    const c = center(dot);
    await drag(c, { x: c.x + 30, y: c.y + 12 });
    const moved = (await until((n) => n[ids.dot].transform.e > before.transform.e + 40, "dragging its middle moves it"))[ids.dot];
    check(moved.size.w === 6 && moved.size.h === 6, `…and never resizes it (${moved.size.w}×${moved.size.h})`);
    // Off-centre inside the body (a corner's quarter): still a move.
    const d2 = await boxOf(ids.dot);
    await drag({ x: d2.x + d2.width * 0.8, y: d2.y + d2.height * 0.8 }, { x: d2.x + 40, y: d2.y + 30 });
    const again = (await until((n) => n[ids.dot].transform.e > moved.transform.e + 30, "a press near its corner, inside it, moves it too"))[ids.dot];
    check(again.size.w === 6 && again.size.h === 6, `…still 6×6 (${again.size.w}×${again.size.h})`);
    await shot(OUT, "move-09-dot");
  }

  // 10. Hold to pan (S4.0): press empty canvas, hold still ~250 ms → the hand arms, dragging pans;
  // an immediate drag stays the marquee; a held click without moving still deselects.
  await page.keyboard.press("Shift+1");
  await frames();
  {
    const root = page.locator("[data-canvas-root]");
    const cursor = () => root.evaluate((el) => el.style.cursor);
    const ba = await boxOf(ids.a);
    const bb = await boxOf(ids.b);
    const gap = { x: (ba.x + ba.width + bb.x) / 2, y: ba.y + ba.height / 2 };
    const r1 = center(await boxOf(ids.r1));
    await page.mouse.click(r1.x, r1.y);
    await poll(async () => (await selectedIds()).join() === ids.r1, "R1 is selected");
    // Immediate drag: a marquee, the view stays.
    let arm = await holdTimers(250);
    const v0 = await viewport();
    await page.mouse.move(gap.x, gap.y);
    await page.mouse.down();
    await page.mouse.move(gap.x + 10, gap.y + 40, { steps: 4 });
    check(await page.locator(".cv-marquee").count() === 1, "an immediate drag on empty canvas draws a marquee");
    await page.mouse.up();
    await arm();
    const v1 = await viewport();
    check(v1.panX === v0.panX && v1.panY === v0.panY, "…and does not pan");
    await poll(async () => (await selectedIds()).length === 0, "…and a marquee over nothing deselects");
    // Hold, then drag: pans by the drag, the selection stays.
    await page.mouse.click(r1.x, r1.y);
    await poll(async () => (await selectedIds()).join() === ids.r1, "R1 is selected again");
    await page.mouse.move(gap.x, gap.y);
    arm = await holdTimers(250);
    await page.mouse.down();
    check(await cursor() === "default", "the hand has not armed right after the press");
    await arm();
    await poll(async () => await cursor() === "grab", "held still ~250 ms, the grab cursor shows (the hand armed)");
    check((await selectedIds()).join() === ids.r1, "…and the selection is still there");
    await page.mouse.move(gap.x + 60, gap.y + 30, { steps: 6 });
    check(await cursor() === "grabbing", "dragging after arming shows the grabbing cursor");
    await shot(OUT, "move-10-hold-pan");
    await page.mouse.up();
    const v2 = await viewport();
    check(Math.abs(v2.panX - v1.panX - 60) < 1 && Math.abs(v2.panY - v1.panY - 30) < 1, `the drag pans the view by the pointer's travel (${(v2.panX - v1.panX).toFixed(1)}, ${(v2.panY - v1.panY).toFixed(1)})`);
    check(await page.locator(".cv-marquee").count() === 0, "…without a marquee");
    check((await selectedIds()).join() === ids.r1, "…and keeps the selection (like Space-drag)");
    check(await cursor() === "default", "the cursor is back to the arrow on release");
    // Held still and released without moving: an ordinary click (deselects), no pan.
    await page.mouse.down();
    await poll(async () => await cursor() === "grab", "(the hand arms again)");
    await page.mouse.up();
    const v3 = await viewport();
    check(v3.panX === v2.panX && v3.panY === v2.panY, "a held click without moving does not pan");
    await poll(async () => (await selectedIds()).length === 0, "…and deselects, like a click");
    check(await cursor() === "default", "…and the cursor is the arrow again");
  }

  check(errors.length === 0, `no console errors${errors.length ? `: ${errors.join(" | ")}` : ""}`);
  console.log("\nMOVE PASSED");
} catch (e) {
  console.error(e.message ?? e);
  await page.screenshot({ path: `${OUT}/int-move-failure.png` }).catch(() => {});
  if (errors.length) console.error("console errors:", errors);
  process.exitCode = 1;
} finally {
  await browser.close();
}
