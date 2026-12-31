// Editor smoke test against a real vangogh-server + Vite dev server.
//
//   cargo run -p vangogh-server -- --workspace /tmp/vangogh-smoke &   # port 7410
//   pnpm dev:web &                                              # port 5173
//   node apps/web/e2e/editor-smoke.mjs [screenshot-dir]
//
// Drives the UI like a user (create project + file, draw, move, resize, rename, switch device,
// undo/redo, reload) and checks every step against the server's copy of the document.

import { BASE, byKind, center, helpers, launch } from "./lib.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch();
let fileId = "";
const { check, doc, until, progressShot, settled, boxOf, drag, nextStep, poll, drawn, colorAt } = helpers(page, () => fileId);
const shot = (name) => progressShot(`${OUT}/int-${nextStep()}-${name}.png`);

const near = (a, b, tol = 6) => !!a && a.every((v, i) => Math.abs(v - b[i]) <= tol);

try {
  // 1. Project + file through the UI.
  await page.goto(BASE);
  await page.getByRole("button", { name: "New project" }).first().click();
  await page.locator("#np-name").fill(`Smoke ${Date.now() % 100000}`);
  await page.getByRole("button", { name: "Create project" }).click();
  await page.getByRole("button", { name: "New file" }).first().click();
  // UF1.4: the project picker opens in front of its dialog (it rendered behind it).
  await page.getByRole("button", { name: /^Project: / }).click();
  const projectItem = page.getByRole("menuitemradio").first();
  await projectItem.waitFor();
  check(await projectItem.evaluate((el) => { const r = el.getBoundingClientRect(); return el.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); }), "the project picker shows in front of the New design file dialog");
  await projectItem.click();
  await page.locator("#nf-name").fill("Checkout");
  await page.getByRole("button", { name: "Create file" }).click();
  await page.waitForURL(/\/files\//);
  fileId = page.url().split("/files/")[1];
  await page.getByText("Saved", { exact: true }).waitFor();
  check(true, `editor open on file ${fileId}`);
  const canvas = await page.locator("[data-canvas-root]").boundingBox();

  // 2. Frame tool: its presets list in the sidebar; iPhone 16 → a phone screen.
  await page.keyboard.press("f");
  const presets = page.getByRole("complementary", { name: "Frame presets" });
  await presets.getByRole("button", { name: "Phone" }).click();
  await presets.getByRole("button", { name: /^iPhone 16/ }).first().click();
  let nodes = await until((n) => byKind(n, "frame").length === 1, "F + the iPhone 16 preset creates a screen");
  const screen = byKind(nodes, "frame")[0];
  check(screen.screen?.device === "phone" && screen.size.w === 393, "the screen is an iPhone 16 (393 wide)");
  await page.keyboard.press("Shift+1");
  await shot("screen");

  // 3. Shapes and text inside the screen.
  const sb = await boxOf(screen.id);
  // Define fixture dimensions in document units so fitting different windows cannot put the drag inside a snap band.
  const scale = sb.width / screen.size.w;
  await page.keyboard.press("r");
  await drag({ x: sb.x + 30 * scale, y: sb.y + 40 * scale }, { x: sb.x + 150 * scale, y: sb.y + 110 * scale });
  nodes = await until((n) => byKind(n, "rectangle").length === 1, "R + drag creates a rectangle");
  const rect = byKind(nodes, "rectangle")[0];
  check(rect.parent === screen.id, "the rectangle was created inside the screen");

  await page.keyboard.press("o");
  await page.keyboard.down("Shift");
  await drag({ x: sb.x + 40 * scale, y: sb.y + 180 * scale }, { x: sb.x + 120 * scale, y: sb.y + 220 * scale });
  await page.keyboard.up("Shift");
  nodes = await until((n) => byKind(n, "ellipse").length === 1, "O + Shift-drag creates an ellipse");
  const ellipse = byKind(nodes, "ellipse")[0];
  check(Math.abs(ellipse.size.w - ellipse.size.h) < 0.01, "Shift keeps the ellipse circular");

  await page.keyboard.press("t");
  await page.mouse.click(sb.x + 40 * scale, sb.y + 300 * scale);
  await page.locator(".cv-text-editor").waitFor();
  await page.keyboard.type("Hello vanGogh");
  await shot("typing");
  // Figma: Enter adds a line; Esc finishes and keeps the text.
  await page.keyboard.press("Escape");
  // The layer is created on the first key and its characters sync just after: wait for the typed text, not just the node.
  nodes = await until((n) => byKind(n, "text").length === 1 && byKind(n, "text")[0].text?.characters === "Hello vanGogh", "T + click + type creates a text layer");
  const text = byKind(nodes, "text")[0];
  check(text.text.characters === "Hello vanGogh" && text.parent === screen.id, `text content and parent are right (${JSON.stringify(text.text.characters)}, ${text.parent === screen.id})`);
  await page.locator('.tb-btn[aria-label="Move"][aria-pressed="true"]').waitFor();
  check(true, "tools return to Move after creating");
  await shot("shapes");

  // 4. Move: one drag = one command = one undo step.
  const rb = await boxOf(rect.id);
  await page.mouse.click(center(rb).x, center(rb).y);
  const zoomText = await page.locator(".topbar__zoom").innerText();
  const zoom = parseInt(zoomText, 10) / 100;
  await drag(center(rb), { x: center(rb).x + 50 * zoom, y: center(rb).y + 20 * zoom });
  // Within snapping distance: the rectangle may snap to the text layer's (measured) edges.
  nodes = await until((n) => Math.abs(n[rect.id].transform.e - (rect.transform.e + 50)) <= 3, "drag moves the rectangle ~50px right");
  await page.keyboard.press("Control+z");
  await until((n) => n[rect.id].transform.e === rect.transform.e && n[rect.id].transform.f === rect.transform.f, "a single undo restores the drag");
  await page.keyboard.press("Control+Shift+z");
  nodes = await until((n) => n[rect.id].transform.e !== rect.transform.e, "redo re-applies it");
  const moved = nodes[rect.id];

  // 5. Resize from the bottom-right handle.
  // Wait for the overlay to settle where the redo put the rectangle.
  const handle = page.locator('[data-handle="se"]');
  let hb;
  await poll(async () => {
    const box = await boxOf(rect.id);
    hb = await handle.boundingBox();
    return hb && Math.abs(center(hb).x - box.x - box.width) < 3 && Math.abs(center(hb).y - box.y - box.height) < 3;
  }, "(the handles are where the redo put the rectangle)");
  await drag(center(hb), { x: center(hb).x + 30 * zoom, y: center(hb).y + 20 * zoom });
  nodes = await until((n) => Math.abs(n[rect.id].size.w - (moved.size.w + 30)) <= 1 && Math.abs(n[rect.id].size.h - (moved.size.h + 20)) <= 1, "SE handle resizes by ~30×20");

  // Resize from the top-left handle moves the origin in the same single step. The page has the
  // SE resize first (a drag that starts before its answer resizes the old box).
  await settled();
  const nw = await page.locator('[data-handle="nw"]').boundingBox();
  const before = nodes[rect.id];
  await drag(center(nw), { x: center(nw).x - 10 * zoom, y: center(nw).y - 10 * zoom });
  nodes = await until((n) => n[rect.id].transform.e < before.transform.e && n[rect.id].size.w > before.size.w, "NW handle grows up-left");
  await page.keyboard.press("Control+z");
  await until((n) => n[rect.id].transform.e === before.transform.e && n[rect.id].size.w === before.size.w, "one undo reverts the NW resize");

  // 6. Nudge with arrows.
  const pre = (await doc())[rect.id].transform;
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Shift+ArrowDown");
  await until((n) => n[rect.id].transform.e === pre.e + 2 && n[rect.id].transform.f === pre.f + 10, "arrows nudge 1px, Shift+arrow 10px");
  await page.keyboard.press("Control+z");
  await until((n) => n[rect.id].transform.e === pre.e && n[rect.id].transform.f === pre.f, "one undo reverts a burst of nudges");
  await page.keyboard.press("Control+Shift+z");
  await until((n) => n[rect.id].transform.e === pre.e + 2 && n[rect.id].transform.f === pre.f + 10, "and one redo re-applies it");
  await shot("edited");

  // 7. Rename in the layers panel.
  await page.getByRole("button", { name: "Layers" }).click();
  const row = page.locator(`.layer-row[data-id="${rect.id}"]`);
  await row.dblclick();
  await page.getByRole("textbox", { name: "Layer name" }).fill("Card");
  await page.keyboard.press("Enter");
  await until((n) => n[rect.id].name === "Card", "double-click in Layers renames (node.rename)");

  // 8. Device switch from the screen header, then undo/redo.
  await page.locator(".screen-header__device").first().click();
  await page.getByRole("menuitemradio", { name: /Tablet/ }).click();
  await until((n) => n[screen.id].size.w === 834 && n[screen.id].screen.device === "tablet", "header dropdown switches the screen to Tablet (834)");
  await page.keyboard.press("Shift+1");
  await shot("tablet");
  await page.keyboard.press("Control+z");
  await until((n) => n[screen.id].size.w === 393 && n[screen.id].screen.device === "phone", "undo restores the phone size");

  // 9. Duplicate, group, delete.
  const textBox = await boxOf(text.id);
  await page.mouse.click(center(textBox).x, center(textBox).y);
  await page.keyboard.press("Control+d");
  nodes = await until((n) => byKind(n, "text").length === 2, "⌘D duplicates the text");
  const copy = byKind(nodes, "text").find((n) => n.id !== text.id);
  await page.waitForFunction((id) => {
    const sel = document.querySelector(".layer-row[data-selected]");
    return sel && sel.getAttribute("data-id") !== id;
  }, text.id);
  check(true, "the copy is selected");
  await page.keyboard.press("Delete");
  await until((n) => byKind(n, "text").length === 1 && !n[copy.id], "Delete removes the duplicate");
  await poll(async () => !(await drawn(copy.id)), "the canvas no longer draws it");

  // 10. Visual edits: inline text edit + mini-inspector fill.
  await page.keyboard.press("e");
  const tb = await boxOf(text.id);
  await page.mouse.click(center(tb).x, center(tb).y);
  await page.locator(".cv-text-editor").waitFor();
  await page.keyboard.press("Control+a");
  await page.keyboard.type("Welcome back");
  await page.keyboard.press("Escape");
  await until((n) => n[text.id].text.characters === "Welcome back", "Visual edits: click text, type, Esc → text.setContent");
  const rb2 = await boxOf(rect.id);
  await page.mouse.click(center(rb2).x, center(rb2).y);
  await page.locator(".ve").waitFor();
  await page.locator('.ve__swatch[aria-label="#1473E6"]').click();
  await until((n) => Math.abs(n[rect.id].fills[0].color.b - 0xe6 / 255) < 0.01, "mini-inspector swatch sets the fill (node.setFill)");
  await page.getByRole("button", { name: "Center horizontally in container" }).click();
  await until((n) => Math.abs(n[rect.id].transform.e + n[rect.id].size.w / 2 - n[screen.id].size.w / 2) < 0.01, "mini-inspector Align centers the layer in its screen (node.align)");
  await shot("visual-edits");

  // 11. Right panel: type a width.
  await page.keyboard.press("v");
  const w = page.getByRole("textbox", { name: "Width" });
  await w.fill("200");
  await w.press("Enter");
  await until((n) => n[rect.id].size.w === 200, "Design panel W commits node.resize");
  await shot("panel");

  // 12. Marquee from empty canvas selects the shapes inside the screen.
  const sb2 = await boxOf(screen.id);
  await page.keyboard.press("Escape");
  await drag({ x: sb2.x - 40, y: sb2.y + 20 }, { x: sb2.x + sb2.width * 0.8, y: sb2.y + sb2.height * 0.45 });
  const selected = await page.locator(".layer-row[data-selected]").count();
  check(selected >= 2, `marquee selects layers inside the screen (${selected})`);

  // 13. Reload: everything persisted.
  await page.reload();
  await page.getByText("Saved", { exact: true }).waitFor();
  nodes = await doc();
  check(nodes[rect.id]?.name === "Card" && nodes[rect.id].size.w === 200, "after reload: renamed + resized rectangle persisted");
  check(nodes[text.id]?.text.characters === "Welcome back", "after reload: edited text persisted");
  // The engine draws the reloaded document: the rectangle's fill just inside its bottom-right corner.
  const fill = nodes[rect.id].fills.find((p) => p.type === "solid")?.color;
  const card = await boxOf(rect.id);
  await poll(async () => near(await colorAt(card.x + card.width - 3, card.y + card.height - 3), [fill.r, fill.g, fill.b].map((v) => Math.round(v * 255))), "after reload: the canvas draws the document");
  await shot("reloaded");

  // 14. Pictures of screens come from the server's renderer (P1.7.3b): the Screens overview's cards
  // and Home's Recent screens.
  await page.goto(`${BASE}/files/${fileId}/screens`);
  const native = page.locator(".screen-card__thumb[data-native] .screen-card__img").first();
  await native.waitFor();
  check(await native.evaluate((img) => img.naturalWidth > 0 && img.src.includes("/thumbnail?node=")), "the Screens overview shows each screen's server rendering");
  await shot("screens-overview");
  await page.goto(`${BASE}/`);
  await page.locator('.recent-screen__thumb[data-state="ready"] img').first().waitFor();
  check(true, "Home's Recent screens show the screen's picture");
  await shot("home-recent-screens");

  const relevant = errors.filter((e) => !/favicon|DevTools/.test(e));
  check(relevant.length === 0, `no console errors${relevant.length ? `: ${relevant.join(" | ")}` : ""}`);
  console.log("\nSMOKE PASSED");
} catch (err) {
  await page.screenshot({ path: `${OUT}/int-smoke-failure.png` }).catch(() => {});
  console.error(String(err?.stack ?? err));
  if (errors.length) console.error("console errors:\n" + errors.join("\n"));
  process.exitCode = 1;
} finally {
  await browser.close();
}
