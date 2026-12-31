// Version history (S4.4c, Figma's File ▸ Show version history): Save to version history (⌥⌘S),
// the list, a read-only preview on the canvas, Restore (one undo step), Name this version, Purge
// (hold to confirm). Needs `vangogh-server --ai-demo` + `pnpm dev:web`.   node apps/web/e2e/editor-versions.mjs [screenshot-dir]

import { BASE, center, helpers, launch, syncCommands, hex } from "./lib.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch({ demo: true });
page.setDefaultTimeout(30_000);
let fileId = "";
const { check, until, frames, boxOf, shot, poll, colorAt, atOnce, holdToConfirm } = helpers(page, () => fileId);

const fillOf = (n) => hex(n.fills[0].color);
const panel = page.getByRole("complementary", { name: "Version history" });
const line = page.locator(".status-line");

try {
  const project = await (await page.request.post(`${BASE}/api/projects`, { data: { name: `Versions ${Date.now() % 100000}` } })).json();
  const file = await (await page.request.post(`${BASE}/api/projects/${project.id}/files`, { data: { name: "Login" } })).json();
  fileId = file.id;
  const c = await syncCommands(fileId, page);
  const screen = (await c.exec("frame.create", { device: "phone", name: "Login" })).select[0];
  await c.exec("node.setFill", { ids: [screen], color: "#FFFFFF" });
  const button = (await c.exec("shape.createRectangle", { parent: screen, x: 24, y: 272, w: 345, h: 48, name: "Sign in button" })).select[0];
  await c.exec("node.setFill", { ids: [button], color: "#111111" });

  await page.goto(`${BASE}/files/${fileId}`);
  await page.getByText("Saved", { exact: true }).waitFor();
  await page.keyboard.press("Shift+1");
  await frames();

  // File ▸ Show version history: the right sidebar lists the history (empty at first).
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.getByRole("menuitem", { name: "File", exact: true }).click();
  await page.getByRole("menuitem", { name: "Show version history" }).click();
  await panel.waitFor();
  await panel.getByText("No versions yet").waitFor();
  check(true, "an empty history says when vanGogh saves versions");
  await shot(OUT, "versions-01-empty");

  // ⌥⌘S: Save to version history, with a title.
  await page.keyboard.press("Control+Alt+s");
  const dialog = page.getByRole("dialog", { name: "Save to version history" });
  await dialog.getByLabel("Title").fill("Black button");
  await dialog.getByLabel("Description").fill("Before the blue experiment");
  await dialog.getByRole("button", { name: "Save" }).click();
  await line.filter({ hasText: "Saved “Black button”" }).waitFor();
  await panel.locator(".vh-row", { hasText: "Black button" }).first().waitFor();
  check(true, "Save to version history records a named version");

  // Another change, saved without a name.
  await c.exec("node.setFill", { ids: [button], color: "#1473E6" });
  await page.keyboard.press("Control+Alt+s");
  await dialog.getByRole("button", { name: "Save" }).click();
  await line.filter({ hasText: "Saved a version" }).waitFor();
  await panel.locator(".vh-row", { hasText: "Saved version" }).first().waitFor();
  await page.keyboard.press("Control+Alt+s");
  await dialog.getByRole("button", { name: "Save" }).click();
  await line.filter({ hasText: "Nothing changed since the last version." }).waitFor();
  check(true, "saving again with nothing changed says so");
  await shot(OUT, "versions-02-list");

  // Preview the named version: read-only, on every surface; the live file is untouched.
  const bb = await boxOf(button);
  const fillAt = () => colorAt(bb.x + 10, bb.y + bb.height / 2);
  const shows = (rgb) => async () => (await fillAt())?.every((v, i) => Math.abs(v - rgb[i]) <= 6);
  await poll(shows([20, 115, 230]), "the canvas shows the current (blue) button");
  await panel.locator(".vh-row[data-named] .vh-row__main").first().click();
  const banner = page.getByRole("region", { name: "Version preview" });
  await banner.getByText("1 layer differs from the current version").waitFor();
  check(true, "the preview says how the version differs from the current version");
  await poll(shows([17, 17, 17]), "previewing shows the version's (black) button on the canvas");
  await panel.locator(".vh-row[data-selected]").getByText(/^(\d+ layers? changed since the previous version|The first version: \d+ layers?)$/).waitFor();
  check(true, "the selected version says what it changed since the previous version");
  await shot(OUT, "versions-03-preview");
  // Edits are refused while a version is shown.
  await page.mouse.click(center(bb).x, center(bb).y);
  await page.keyboard.press("Delete");
  await line.filter({ hasText: "This is an earlier version." }).waitFor();
  check(fillOf((await (await page.request.get(`${BASE}/api/files/${fileId}/document`)).json()).nodes[button]) === "#1473E6", "the preview never changes the live file");
  // Back to the current version.
  await banner.getByRole("button", { name: "Back to current version" }).click();
  await banner.waitFor({ state: "detached" });
  await poll(shows([20, 115, 230]), "back to the current version shows the blue button again");

  // Restore: one undoable step; ⌘Z takes it back.
  await panel.locator(".vh-row[data-named] .vh-row__main").first().click();
  await banner.getByRole("button", { name: "Restore" }).click();
  await line.filter({ hasText: "Restored “Black button”" }).waitFor();
  await until((n) => fillOf(n[button]) === "#111111", "Restore brings the version back");
  await panel.locator(".vh-row", { hasText: "Restored “Black button”" }).first().waitFor();
  check(true, "the restore is a version of its own");
  await shot(OUT, "versions-04-restored");
  await page.keyboard.press("Control+z");
  await until((n) => fillOf(n[button]) === "#1473E6", "⌘Z undoes the restore in one step");

  // Name this version (the unnamed one).
  const unnamed = panel.locator(".vh-row", { hasText: "Saved version" }).first();
  await unnamed.getByRole("button", { name: /^Version actions/ }).click();
  await page.getByRole("menuitem", { name: "Name this version" }).click();
  const nameDialog = page.getByRole("dialog", { name: "Name this version" });
  await nameDialog.getByLabel("Title").fill("Blue button");
  await nameDialog.getByRole("button", { name: "Save" }).click();
  await panel.locator(".vh-row[data-named]", { hasText: "Blue button" }).first().waitFor();
  check(true, "Name this version names it");

  // Purge: held to confirm; a click purges nothing.
  const restoreRow = panel.locator(".vh-row", { hasText: "Restored “Black button”" }).first();
  await restoreRow.getByRole("button", { name: /^Version actions/ }).click();
  await page.getByRole("menuitem", { name: "Purge this version…" }).click();
  const purge = page.getByRole("dialog", { name: "Purge this version?" });
  check((await purge.innerText()).includes("can't be restored"), "purge says what it does and doesn't cover");
  const hold = purge.getByRole("button", { name: /Hold to purge/ });
  await purge.locator('.hold-btn[data-state="armed"]').waitFor();
  await atOnce(() => hold.click());
  await line.filter({ hasText: "Press and hold to purge." }).waitFor();
  check(await purge.isVisible(), "a click purges nothing");
  await shot(OUT, "versions-05-purge");
  await holdToConfirm(hold, "keyboard");
  await line.filter({ hasText: "Version purged: Restored “Black button”" }).waitFor();
  await restoreRow.waitFor({ state: "detached" });
  check(true, "holding purges the version from the history");
  await shot(OUT, "versions-06-purged");

  // An accepted AI run records a version: vanGogh AI, accepted by You; the run links to it.
  await page.mouse.click(center(bb).x, center(bb).y);
  await page.keyboard.press("Control+Enter");
  const qp = page.getByRole("dialog", { name: "Ask AI" });
  await qp.getByLabel("Prompt").fill("Make it green #2D9D78");
  await qp.getByLabel("Prompt").press("Enter");
  await page.locator(".review-bar[data-state='review']").getByRole("button", { name: "Accept" }).click();
  await until((n) => fillOf(n[button]) === "#2D9D78", "the accepted run lands");
  // Chat and history share the inspector. Return to history after the quick prompt.
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.getByRole("menuitem", { name: "File", exact: true }).click();
  await page.getByRole("menuitem", { name: "Show version history" }).click();
  const runRow = panel.locator(".vh-row", { hasText: "vanGogh AI · accepted by You" }).first();
  await runRow.waitFor();
  check(true, "an accepted run is a version by vanGogh AI, accepted by You");
  await panel.getByRole("button", { name: "Close version history" }).click();
  // A-08: Version lives in each run's details: open them until one offers it.
  const closedRuns = page.locator('.msg--ai .steps__toggle[aria-expanded="false"]');
  while (!(await page.locator(".msg__version").count()) && await closedRuns.count()) await closedRuns.first().click();
  await page.locator(".msg__version").first().click();
  await banner.getByText("vanGogh AI · accepted by You").waitFor();
  check(true, "the run in the transcript opens its version");
  await shot(OUT, "versions-07-run-version");
  await page.keyboard.press("Escape");
  await banner.waitFor({ state: "detached" });

  // Activity: the applied run's row links to its version, shown in the file.
  await page.goto(`${BASE}/activity`);
  const actRow = page.locator(".act-row[data-kind='run']", { hasText: "Make it green" }).first();
  await actRow.locator(".act-row__head").click();
  await actRow.getByRole("button", { name: "Show version" }).click();
  await page.waitForURL(`**/files/${fileId}`);
  await banner.getByText("vanGogh AI · accepted by You").waitFor();
  await panel.locator(".vh-row[data-selected]", { hasText: "vanGogh AI · accepted by You" }).waitFor();
  check(true, "Activity ▸ Show version opens the run's version in the file");
  await shot(OUT, "versions-08-activity-version");
  await page.keyboard.press("Escape");
  await banner.waitFor({ state: "detached" });

  c.close();
  check(errors.length === 0, `no console errors${errors.length ? `: ${errors.join(" | ")}` : ""}`);
  console.log("\nVERSIONS PASSED");
} catch (e) {
  console.error(e.message ?? e);
  await page.screenshot({ path: `${OUT}/int-versions-failure.png` }).catch(() => {});
  if (errors.length) console.error("console errors:", errors);
  process.exitCode = 1;
} finally {
  await browser.close();
}
