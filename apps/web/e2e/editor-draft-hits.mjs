// What a press hits is what the canvas shows. An AI draft is drawn over the document: a press on a
// drafted layer must never move the committed layer hidden under it, nor one the draft moved away;
// Layers and selection list what is shown, and keys refuse edits to drafted layers too. Checked
// while a run drafts and while it waits, in Before, with a second run, after a reload and a
// reconnect, in a version preview and on a second page.
// Needs `vangogh-server` + Vite.   node apps/web/e2e/editor-draft-hits.mjs [screenshot-dir]

import { BASE, center, helpers, launch } from "./lib.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch();
page.setDefaultTimeout(30_000);
let fileId = "";
const { check, exec, doc, until, poll, frames, settled, boxOf, colorAt, drag, selectedIds } = helpers(page, () => fileId);
const line = page.locator(".status-line");
const api = async (method, path, data) => {
  const r = await page.request[method](`${BASE}/api${path}`, data === undefined ? undefined : { data });
  return { status: r.status(), body: await r.json().catch(() => null) };
};

const RED = [217, 45, 32];
const TEAL = [14, 147, 132];
const near = (rgb) => async (p) => (await colorAt(p.x, p.y))?.every((v, i) => Math.abs(v - rgb[i]) <= 8);
const at = (n, id) => `${n[id].transform.e},${n[id].transform.f}`;

/** An external run on this file, with its draft calls. Left running until `finish`. */
async function startRun(prompt) {
  const run = await api("post", `/files/${fileId}/runs`, { prompt, scope: [], agent: { name: "claude-code", version: "2.1" } });
  if (run.status !== 201) throw new Error(`start run: ${run.status} ${JSON.stringify(run.body)}`);
  const id = run.body.runId;
  const call = async (name, input) => {
    const r = (await api("post", `/files/${fileId}/runs/${id}/calls`, { calls: [{ name, input }] })).body.results[0];
    if (!r.ok) throw new Error(`${name}: ${r.result}`);
    return r.result;
  };
  const finish = async () => {
    let done = await api("post", `/files/${fileId}/runs/${id}/finish`, { summary: prompt });
    if (done.status === 409) done = await api("post", `/files/${fileId}/runs/${id}/finish`, { summary: prompt, remaining: ["Left for review."] });
    if (done.status !== 200) throw new Error(`finish: ${done.status} ${JSON.stringify(done.body)}`);
  };
  return { id, call, finish };
}
const created = (result) => result.match(/id="(\d+:\d+)"/)[1];

try {
  const project = (await api("post", "/projects", { name: `Draft hits ${Date.now() % 100000}` })).body;
  fileId = (await api("post", `/projects/${project.id}/files`, { name: "Board" })).body.id;
  const board = (await exec("frame.create", { name: "Board", x: 0, y: 0, w: 600, h: 400, fill: "#FFFFFF" })).select[0];
  const red = (await exec("shape.createRectangle", { parent: board, x: 40, y: 40, w: 120, h: 120, name: "Red", fill: "#D92D20" })).select[0];
  const blue = (await exec("shape.createRectangle", { parent: board, x: 240, y: 40, w: 80, h: 80, name: "Blue", fill: "#1570EF" })).select[0];
  await exec("page.create", { name: "Second" });
  const second = Object.values(await doc()).find((n) => n.kind === "page" && n.name === "Second").id;
  const green = (await exec("shape.createRectangle", { parent: second, x: 40, y: 40, w: 120, h: 120, name: "Green", fill: "#079455" })).select[0];

  // Run A drafts an opaque teal square over Red and moves Blue 200 px down.
  const a = await startRun("Cover the red square and move the blue one down");
  const teal = created(await a.call("markup_apply", { parent: board, markup: `<Rect name="Teal" x=40 y=40 w=120 h=120 fill="#0E9384"/>` }));
  await a.call("run_command", { command: "node.translate", args: { ids: [blue], dx: 0, dy: 200 } });
  const before = await doc();

  // The file's socket goes through here, so the test can drop it (a reconnect, not a reload).
  let opened = 0;
  let socket = null;
  await page.routeWebSocket((url) => url.pathname === `/api/files/${fileId}/sync`, (ws) => {
    const server = ws.connectToServer();
    opened++;
    socket = () => Promise.all([ws.close(), server.close()]);
  });

  await page.goto(`${BASE}/files/${fileId}`);
  await page.getByText("Saved", { exact: true }).waitFor();
  await page.keyboard.press("Shift+1");
  await frames();
  const redAt = center(await boxOf(red));
  await poll(() => near(TEAL)(redAt), "while run A drafts, the canvas shows its teal square over Red");

  // 1. A drag on the teal pixels moves nothing committed: not Red underneath it.
  await drag(redAt, { x: redAt.x + 60, y: redAt.y + 20 });
  await settled();
  check(at(await doc(), red) === at(before, red), `dragging the drafted teal square leaves the hidden Red where it is (at ${at(await doc(), red)})`);
  await line.filter({ hasText: "part of the AI suggestion" }).waitFor();

  // 2. What a click selects is the layer shown there, and Layers lists it.
  await page.mouse.click(redAt.x, redAt.y);
  await poll(async () => JSON.stringify(await selectedIds()) === JSON.stringify([teal]), "a click on the teal pixels selects Teal, listed in Layers");
  const rowOf = (id) => page.locator(`.layer-row[data-id="${id}"]`);
  await rowOf(teal).getByRole("img", { name: "Change to review" }).waitFor();
  await rowOf(board).getByText("2 changes").waitFor();
  check(true, "Layers marks the drafted Teal and counts the board's two changes, as Review does");
  // Keys refuse to change it too: Delete leaves it drafted and drawn.
  await page.keyboard.press("Delete");
  await line.filter({ hasText: "part of the AI suggestion" }).waitFor();
  await poll(() => near(TEAL)(redAt), "Delete on the drafted Teal is refused: it is still drawn");

  // 3. Blue is drawn where the draft moved it: a drag there doesn't move the committed Blue, and
  //    neither does one where the committed Blue still is, which now shows the board.
  const blueShown = center(await boxOf(blue));
  const blueLive = { x: blueShown.x, y: blueShown.y - 200 * (await page.evaluate(() => window.__vangoghTest.viewport().zoom)) };
  await drag(blueShown, { x: blueShown.x + 40, y: blueShown.y });
  await settled();
  await drag(blueLive, { x: blueLive.x + 40, y: blueLive.y });
  await settled();
  check(at(await doc(), blue) === at(before, blue), "neither the moved Blue nor the place it left can drag the committed Blue");
  await page.mouse.click(blueShown.x, blueShown.y);
  await poll(async () => JSON.stringify(await selectedIds()) === JSON.stringify([blue]), "a click on the moved Blue selects Blue");
  await page.keyboard.press("ArrowRight");
  await settled();
  check(at(await doc(), blue) === at(before, blue), "an arrow key doesn't nudge the committed Blue either");

  // 4. Once run A waits for review the hint offers Review. In Before the document is shown: there
  //    Red is what is hit.
  await a.finish();
  const bar = page.getByRole("region", { name: "AI suggestion" });
  await bar.getByRole("radio", { name: "Before" }).waitFor();
  await drag(redAt, { x: redAt.x + 60, y: redAt.y + 20 });
  await line.filter({ hasText: "Accept it in Review to edit it." }).getByRole("button", { name: "Review" }).waitFor();
  check(at(await doc(), red) === at(before, red), "while run A waits, a drag on Teal is refused and the hint offers Review");
  await bar.getByRole("radio", { name: "Before" }).click();
  await poll(() => near(RED)(redAt), "Before shows Red");
  await drag(redAt, { x: redAt.x + 30, y: redAt.y });
  await until((n) => n[red].transform.e > before[red].transform.e, "in Before, a drag on Red moves Red");
  await page.keyboard.press("Control+z");
  await until((n) => at(n, red) === at(before, red), "⌘Z puts Red back");
  await bar.getByRole("radio", { name: "After" }).click();
  await poll(() => near(TEAL)(redAt), "After shows Teal again");

  // 5. A second run's draft is shown instead: Teal isn't drawn, so Red is what a press hits.
  const b = await startRun("Add a purple square");
  const purple = created(await b.call("markup_apply", { parent: board, markup: `<Rect name="Purple" x=400 y=40 w=120 h=120 fill="#7A5AF8"/>` }));
  const purpleAt = center(await boxOf(purple, 10_000));
  await poll(() => near(RED)(redAt), "with run B in view, Red shows where run A's Teal was");
  await drag(redAt, { x: redAt.x + 30, y: redAt.y });
  await until((n) => n[red].transform.e > before[red].transform.e, "a drag on the Red shown moves Red");
  await page.keyboard.press("Control+z");
  await until((n) => at(n, red) === at(before, red), "⌘Z puts Red back");
  await drag(purpleAt, { x: purpleAt.x + 30, y: purpleAt.y });
  await settled();
  check(at(await doc(), board) === at(before, board), "a drag on run B's purple square moves nothing committed");

  // 6. After a reload the draft is shown and guarded the same way.
  await page.reload();
  await page.getByText("Saved", { exact: true }).waitFor();
  await poll(() => near([122, 90, 248])(purpleAt), "after a reload run B's purple square is shown again");
  await drag(purpleAt, { x: purpleAt.x + 30, y: purpleAt.y });
  await settled();
  await line.filter({ hasText: "part of the AI suggestion" }).waitFor();
  check(at(await doc(), board) === at(before, board), "after a reload, a drag on the draft still moves nothing committed");

  // 7. The socket drops and the editor reconnects on its own: the draft is still shown and guarded.
  const sockets = opened;
  await socket();
  await poll(() => opened > sockets, "the editor reconnects after its socket drops", 15_000);
  await page.getByText("Saved", { exact: true }).waitFor();
  await poll(() => near([122, 90, 248])(purpleAt), "after the reconnect run B's purple square is shown");
  await drag(purpleAt, { x: purpleAt.x + 30, y: purpleAt.y });
  await settled();
  await line.filter({ hasText: "part of the AI suggestion" }).waitFor();
  check(at(await doc(), board) === at(before, board), "after the reconnect, a drag on the draft still moves nothing committed");

  // 8. A version preview draws the version, without the draft, and refuses edits.
  await page.keyboard.press("Control+Alt+s");
  const save = page.getByRole("dialog", { name: "Save to version history" });
  await save.getByLabel("Title").fill("Without purple");
  await save.getByRole("button", { name: "Save" }).click();
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.getByRole("menuitem", { name: "File", exact: true }).click();
  // A chosen menu fades out over 90 ms (M-01 §7): meanwhile a press goes to what is under it.
  const item = await page.getByRole("menuitem", { name: "Show version history" }).elementHandle();
  const closing = await page.evaluate(async (item) => {
    const surface = item.closest('[role="menu"]');
    const r = surface.getBoundingClientRect();
    // Look in the same turn as the close renders: a timer can fire before it, or after the fade.
    const closed = new Promise((done) => {
      new MutationObserver(() => surface.dataset.state === "closed" && done()).observe(surface, { attributeFilter: ["data-state"] });
      setTimeout(done, 2000);
    });
    item.click();
    await closed;
    const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    return { fading: surface.isConnected && surface.dataset.state === "closed", hit: hit.closest("[data-radix-popper-content-wrapper]") ? "menu" : "below" };
  }, item);
  check(closing.fading && closing.hit === "below", `a press on a menu that is fading out reaches what is under it (${JSON.stringify(closing)})`);
  const history = page.getByRole("complementary", { name: "Version history" });
  await history.locator(".vh-row[data-named] .vh-row__main").first().click();
  const banner = page.getByRole("region", { name: "Version preview" });
  await banner.waitFor();
  await poll(async () => !(await near([122, 90, 248])(purpleAt)), "the version preview doesn't draw run B's draft");
  await drag(redAt, { x: redAt.x + 30, y: redAt.y });
  await line.filter({ hasText: "This is an earlier version." }).waitFor();
  check(at(await doc(), red) === at(before, red), "a drag in the version preview changes nothing");
  await banner.getByRole("button", { name: "Back to current version" }).click();
  await banner.waitFor({ state: "detached" });
  await poll(() => near([122, 90, 248])(purpleAt), "back on the current version, run B's draft is drawn again");

  // 9. Another page shows its own layers: there a press at the same place hits Green.
  await page.locator(".topbar__page").click();
  await page.locator(".page-row", { hasText: "Second" }).click();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Shift+1");
  await frames();
  const greenAt = center(await boxOf(green));
  await drag(greenAt, { x: greenAt.x + 30, y: greenAt.y });
  await until((n) => n[green].transform.e > before[green].transform.e, "on the second page a drag moves Green, which is what it shows");

  check(errors.length === 0, `no console errors${errors.length ? `: ${errors.join(" | ")}` : ""}`);
} catch (e) {
  console.error(e);
  await page.screenshot({ path: `${OUT}/int-draft-hits-failure.png` }).catch(() => {});
  process.exitCode = 1;
} finally {
  await browser.close();
}
