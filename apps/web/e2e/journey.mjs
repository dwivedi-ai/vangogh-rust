// The Phase 1 exit journey (TODO P1.X1), all through the UI: create a project and a file, build a
// three-screen wireframe (frames, shapes, text, auto layout), comment and resolve, export PNG + PDF.
// Against a real vangogh-server + Vite:   node apps/web/e2e/journey.mjs [screenshot-dir]

import { BASE, center, helpers, launch } from "./lib.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch();
let fileId = "";
const { check, doc, until, poll, frames, settled, boxOf, drag, shot, selectedIds } = helpers(page, () => fileId);
const byKind = (nodes, kind) => Object.values(nodes).filter((n) => n.kind === kind);
const screensOf = (nodes) => byKind(nodes, "frame").filter((f) => f.screen).sort((a, b) => a.transform.e - b.transform.e);

try {
  // 1. A project and a file, from Home.
  await page.goto(BASE);
  await page.getByRole("button", { name: "New project" }).first().click();
  await page.locator("#np-name").fill(`Journey ${Date.now() % 100000}`);
  await page.getByRole("button", { name: "Create project" }).click();
  await page.getByRole("button", { name: "New file" }).first().click();
  await page.locator("#nf-name").fill("Onboarding");
  await page.getByRole("button", { name: "Create file" }).click();
  await page.waitForURL(/\/files\//);
  fileId = page.url().split("/files/")[1];
  await page.getByText("Saved", { exact: true }).waitFor();
  check(true, "a project and a file, created from Home");
  await page.keyboard.press("Alt+1"); // the Layers panel (the selection checks read its rows)
  await page.locator('[aria-label="Layers"]').first().waitFor();

  // 2. Three phone screens from the Frame tool's presets (nothing selected: with a frame selected a
  // preset resizes it instead).
  for (let i = 1; i <= 3; i++) {
    await page.keyboard.press("Escape");
    await poll(async () => (await selectedIds()).length === 0, `(nothing selected before screen ${i})`);
    await page.keyboard.press("f");
    const presets = page.getByRole("complementary", { name: "Frame presets" });
    await presets.getByRole("button", { name: "Phone" }).click();
    await presets.getByRole("button", { name: /^iPhone 16/ }).first().click();
    await until((n) => screensOf(n).length === i, `screen ${i} from the iPhone 16 preset`);
    await settled();
  }
  await page.keyboard.press("Escape");
  await page.keyboard.press("Shift+1");
  await frames();
  let nodes = await doc();
  const [s1, s2, s3] = screensOf(nodes);
  const screenNames = [s1, s2, s3].map((x) => x.name).sort().join(", ");
  check(screenNames === "iPhone 16 - 1, iPhone 16 - 2, iPhone 16 - 3", `three presets give “iPhone 16 - 1/2/3” (UF2.27; ${screenNames})`);

  // 3. Screen 1: a header bar, an avatar circle and a title.
  let b = await boxOf(s1.id);
  const at = (box, fx, fy) => ({ x: box.x + box.width * fx, y: box.y + box.height * fy });
  await page.keyboard.press("r");
  await drag(at(b, 0.08, 0.06), at(b, 0.92, 0.12));
  await page.keyboard.press("o");
  await drag(at(b, 0.4, 0.2), at(b, 0.6, 0.29));
  await page.keyboard.press("t");
  await page.mouse.click(...Object.values(at(b, 0.2, 0.4)));
  await page.locator(".cv-text-editor").waitFor();
  await page.keyboard.type("Welcome to vanGogh");
  await page.keyboard.press("Escape");
  nodes = await until((n) => byKind(n, "rectangle").length === 1 && byKind(n, "ellipse").length === 1 && byKind(n, "text").some((t) => t.text.characters === "Welcome to vanGogh"), "screen 1: a rectangle, an ellipse and a title");
  check([...byKind(nodes, "rectangle"), ...byKind(nodes, "ellipse")].every((x) => x.parent === s1.id), "…inside the first screen");

  // 4. Screen 2: a card frame with two buttons, laid out with auto layout (⇧A).
  await page.keyboard.press("Escape");
  b = await boxOf(s2.id);
  await page.keyboard.press("f");
  await drag(at(b, 0.1, 0.3), at(b, 0.9, 0.6));
  nodes = await until((n) => byKind(n, "frame").filter((f) => f.parent === s2.id).length === 1, "screen 2: a card frame drawn inside it");
  const card = byKind(nodes, "frame").find((f) => f.parent === s2.id);
  const cb = await boxOf(card.id);
  await page.keyboard.press("r");
  await drag(at(cb, 0.1, 0.2), at(cb, 0.4, 0.5));
  await page.keyboard.press("r");
  await drag(at(cb, 0.55, 0.2), at(cb, 0.85, 0.5));
  nodes = await until((n) => byKind(n, "rectangle").filter((r) => r.parent === card.id).length === 2, "…with two buttons in it");
  const buttons = byKind(nodes, "rectangle").filter((r) => r.parent === card.id).map((r) => r.id);
  await page.keyboard.press("Escape");
  for (const [i, id] of buttons.entries()) {
    const c = center(await boxOf(id));
    await page.keyboard.down("Control");
    if (i) await page.keyboard.down("Shift");
    await page.mouse.click(c.x, c.y);
    if (i) await page.keyboard.up("Shift");
    await page.keyboard.up("Control");
  }
  await poll(async () => (await selectedIds()).join() === [...buttons].sort().join(), "(both buttons selected, ⌘-click and ⇧⌘-click)");
  await page.keyboard.press("Shift+a");
  nodes = await until((n) => buttons.every((id) => n[id] && n[n[id].parent]?.autoLayout?.mode === "horizontal"), "⇧A puts the buttons in a horizontal auto-layout frame");

  // 5. Screen 3: a title and a field.
  await page.keyboard.press("Escape");
  b = await boxOf(s3.id);
  await page.keyboard.press("t");
  await page.mouse.click(...Object.values(at(b, 0.15, 0.15)));
  await page.locator(".cv-text-editor").waitFor();
  await page.keyboard.type("Sign up");
  await page.keyboard.press("Escape");
  await page.keyboard.press("r"); // at once: Esc ends the session without waiting for its commit (P1.X3)
  await drag(at(b, 0.1, 0.3), at(b, 0.9, 0.36));
  nodes = await until((n) => byKind(n, "text").some((t) => t.text.characters === "Sign up" && t.parent === s3.id) && byKind(n, "rectangle").some((r) => r.parent === s3.id), "screen 3: a title and a field");
  await page.keyboard.press("Escape");
  await shot(OUT, "journey-01-wireframe");

  // 6. Comment on screen 1's header, then resolve it.
  const header = byKind(nodes, "rectangle").find((r) => r.parent === s1.id);
  await page.keyboard.press("c");
  const hc = center(await boxOf(header.id));
  await page.mouse.click(hc.x, hc.y);
  const draft = page.getByRole("dialog", { name: "New comment" });
  await draft.waitFor();
  await draft.getByRole("textbox").fill("Make the header taller");
  await draft.getByRole("textbox").press("Enter");
  const thread = page.getByRole("dialog", { name: "Comment thread" });
  await thread.waitFor();
  const threads = async () => (await (await page.request.get(`${BASE}/api/files/${fileId}/comments`)).json());
  check((await threads())[0]?.anchor.nodeId === header.id, "a comment pinned to the header");
  await thread.getByRole("button", { name: "Resolve" }).click();
  await poll(async () => (await threads())[0]?.resolved === true, "…and resolved");
  // The pin goes with the resolved thread; then back to Move (keys pressed while the thread is still
  // closing would go to its reply field).
  await page.locator(".cmt-pin").waitFor({ state: "detached" });
  await page.keyboard.press("Escape");
  await thread.waitFor({ state: "detached" });
  await page.keyboard.press("v");
  await page.getByRole("tab", { name: "Design" }).waitFor(); // the Comments panel gives way to Design

  // 7. Export screen 1 as PNG and PDF from the Export section.
  await page.locator(`.layer-row[data-id="${s1.id}"]`).click();
  await page.getByRole("button", { name: "Add export setting" }).click();
  let [dl] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: `Export ${s1.name}` }).click()]);
  const png = await (await import("node:fs/promises")).readFile(await dl.path());
  check(png.subarray(1, 4).toString() === "PNG" && png.readUInt32BE(16) === 393, `PNG export of screen 1 (${dl.suggestedFilename()}, 393 px wide)`);
  await page.getByRole("button", { name: /^Format: / }).click();
  await page.getByRole("menuitemradio", { name: "PDF" }).click();
  [dl] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: `Export ${s1.name}` }).click()]);
  const pdf = (await (await import("node:fs/promises")).readFile(await dl.path())).toString("latin1");
  check(pdf.startsWith("%PDF-") && pdf.includes("/Count 1"), `PDF export of screen 1 (${dl.suggestedFilename()})`);
  await shot(OUT, "journey-02-exported");

  check(errors.length === 0, `no console errors${errors.length ? `: ${errors.join(" | ")}` : ""}`);
  console.log("\nJOURNEY PASSED");
} catch (e) {
  console.error(e.message ?? e);
  await page.screenshot({ path: `${OUT}/int-journey-failure.png` }).catch(() => {});
  if (errors.length) console.error("console errors:", errors);
  process.exitCode = 1;
} finally {
  await browser.close();
}
