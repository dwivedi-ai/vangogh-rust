// Libraries (P5.1i, 5.W5; Figma § 10–11): file A publishes a library from the Libraries modal
// (description, checklist, hidden items left out); file B adds it, inserts its Button from Assets;
// A changes the Button and publishes again; B sees a quiet dot and the Design tab's "Update
// available", reviews it side by side, takes every update in one step, and one undo restores the
// old version. Removing the library keeps the Button. Needs `vangogh-server` + the web dev server.
//   node apps/web/e2e/editor-libraries.mjs [screenshot-dir]

import { BASE, helpers, launch, syncCommands, hex } from "./lib.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch();
await page.setViewportSize({ width: 1440, height: 900 });
page.setDefaultTimeout(30_000);
let fileId = "";
const { check, until, poll, shot, settled } = helpers(page, () => fileId);

const all = (n) => Object.values(n);
const modal = () => page.getByRole("dialog", { name: "Libraries" });
// Publish over the API: every change as the preview lists it (a publish names what was reviewed).
const publishAll = async (id, description = "") => {
  const pv = await (await page.request.get(`${BASE}/api/files/${id}/library/preview`)).json();
  const items = pv.changes.map((c) => ({ key: c.key, hash: c.hash }));
  return (await page.request.post(`${BASE}/api/files/${id}/library/publish`, { data: { description, items } })).json();
};
const open = async (id) => {
  fileId = id;
  await page.goto(`${BASE}/files/${id}`);
  await page.getByText("Saved", { exact: true }).waitFor();
};
let a = null;
try {
  const project = await (await page.request.post(`${BASE}/api/projects`, { data: { name: `Libraries ${Date.now() % 100000}` } })).json();
  const lib = await (await page.request.post(`${BASE}/api/projects/${project.id}/files`, { data: { name: "Kit" } })).json();
  const app = await (await page.request.post(`${BASE}/api/projects/${project.id}/files`, { data: { name: "App" } })).json();

  // File A (Kit): a Button set with two variants, a brand colour, and a hidden helper.
  a = await syncCommands(lib.id, page);
  const one = async (cmd, args) => (await a.exec(cmd, args)).select[0];
  const col = await one("variable.createCollection", { name: "Color" });
  await one("variable.create", { collection: col, name: "brand", type: "color", value: "#7B61FF" });
  const v = async (name, x, color) => one("frame.create", { x, y: 0, w: 120, h: 40, name, screen: false, fill: color });
  const mains = (await a.exec("component.createMultiple", { ids: [await v("Tone=Blue", 0, "#1473E6"), await v("Tone=Red", 160, "#E5484D")] })).select;
  const set = await one("componentSet.combineAsVariants", { ids: mains, name: "Button" });
  await a.exec("component.createMultiple", { ids: [await v(".Base", 400, "#333333")] });

  // A publishes from the modal: This file ▸ Publish…, a description, the checklist.
  await open(lib.id);
  await page.keyboard.press("Alt+3");
  await modal().waitFor();
  await modal().getByText("Not published · 2 items to publish").waitFor();
  await shot(OUT, "libraries-01-this-file");
  await modal().getByRole("button", { name: "Publish…" }).click();
  const changes = modal().getByRole("group", { name: "Changes" });
  await changes.waitFor();
  const labels = await changes.locator(".lib-change:not(.lib-change--all)").allInnerTexts();
  check(labels.map((s) => s.trim()).sort().join() === "Button,brand", `the checklist lists Button and brand as added (${labels})`);
  check(await changes.getByRole("checkbox", { name: /Changes/ }).isChecked(), "every change starts chosen (the person's own edits, as in Figma)");
  await modal().getByText("1 hidden from publishing").click();
  await modal().getByText("its name starts with . or _").waitFor();
  check(true, ".Base is hidden from publishing, with why");
  await modal().getByLabel("Description").fill("First version");
  await shot(OUT, "libraries-02-publish");
  // Unchecking all disables Publish, with why.
  await changes.getByRole("checkbox", { name: /Changes/ }).uncheck();
  await modal().getByText("Choose the changes to publish.").waitFor();
  check(await modal().getByRole("button", { name: "Publish", exact: true }).isDisabled(), "Publish waits for a choice");
  await changes.getByRole("checkbox", { name: /Changes/ }).check();
  await modal().getByRole("button", { name: "Publish", exact: true }).click();
  await modal().getByText("Published version 1.").waitFor();
  await modal().getByText("Version 1 · up to date").waitFor();
  check(true, "published version 1; This file is up to date");
  check(await modal().getByRole("button", { name: "Publish…" }).isDisabled(), "Publish… is disabled with nothing to publish");
  await shot(OUT, "libraries-03-published");
  await page.keyboard.press("Escape");

  // B (App) adds Kit and inserts its Button from Assets.
  await open(app.id);
  await page.keyboard.press("Alt+3");
  // (Other runs' libraries may be listed too: Kit is the one of this run's project.)
  const kitRow = modal().getByRole("region", { name: "Workspace libraries" }).locator(".lib-row", { hasText: project.name });
  await kitRow.waitFor();
  await shot(OUT, "libraries-04-workspace");
  await kitRow.getByRole("button", { name: "Add to file" }).click();
  await until((n) => n["0:0"].document?.libraries?.[0]?.fileKey === lib.id, "Add to file enables Kit (library.enable)");
  await modal().getByRole("region", { name: "Libraries in this file" }).getByText("Kit").waitFor();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Alt+2");
  const tile = page.locator(".assets").getByRole("region", { name: "Kit" }).getByRole("listitem", { name: /Button/ });
  await tile.waitFor();
  await shot(OUT, "libraries-05-assets");
  await tile.click();
  await page.getByRole("dialog", { name: "Button" }).getByRole("button", { name: "Insert instance" }).click();
  let nodes = await until((n) => all(n).some((x) => x.kind === "instance"), "Insert instance places the library's Button");
  const inst = all(nodes).find((x) => x.kind === "instance");
  const main = nodes[inst.instance.componentId];
  check(main.library?.fileKey === lib.id && main.library.version === "1" && nodes[main.parent].kind === "componentSet", "its main is Kit's copy, version 1, with its set");
  check(hex(inst.fills[0].color) === "#1473E6", "the instance shows Kit's blue");

  // A changes the Button and publishes version 2 (here over the API: the UI path ran above).
  await a.exec("node.setFill", { ids: [mains[0]], color: "#00AA00" });
  const p2 = await publishAll(lib.id, "Green");
  check(p2.version === 2, "Kit publishes version 2");

  // B: a quiet dot (no toast) without a reload — the publish is pushed over B's socket
  // (`library.published`), nothing polls — then the Design tab's Update available, the review.
  const rail = page.getByRole("navigation", { name: "Panels" });
  await poll(async () => (await rail.locator(".rail__badge--info").count()) >= 1, "a dot on the rail (Libraries, notifications), live, no reload", 5000);
  check((await page.locator(".bui-toast").count()) === 0, "no toast");
  await page.getByRole("button", { name: "Layers", exact: true }).click();
  await page.locator(`.layer-row[data-id="${inst.id}"]`).click();
  await page.getByRole("group", { name: "Library update" }).getByText("Kit · version 2").waitFor();
  await shot(OUT, "libraries-06-update-available");
  await page.getByRole("button", { name: "File notifications" }).click();
  await page.getByText("Kit has 1 update").waitFor();
  await shot(OUT, "libraries-07-notifications");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Review update" }).click();
  await modal().getByText("Library · version 2").waitFor();
  await shot(OUT, "libraries-08-review-side");
  await modal().getByRole("radio", { name: "Overlay" }).click();
  await modal().getByLabel("Opacity of the new version").waitFor();
  await shot(OUT, "libraries-09-review-overlay");
  await modal().getByRole("button", { name: "Back" }).click();
  await modal().getByRole("button", { name: "Update all libraries on all pages" }).waitFor();
  await shot(OUT, "libraries-10-updates");
  await modal().getByRole("button", { name: "Update all libraries on all pages" }).click();
  nodes = await until((n) => hex(n[inst.id].fills[0].color) === "#00AA00", "Update all brings the Button to version 2");
  check(nodes[inst.instance.componentId].library.version === "2", "its main is version 2");
  await modal().getByText("Everything is up to date").waitFor();
  await poll(async () => (await rail.locator(".rail__badge--info").count()) === 0, "the dots go");
  await shot(OUT, "libraries-11-up-to-date");
  await page.keyboard.press("Escape");
  await settled();
  // (No click first: selecting is an undo step of its own, UF2.24.)
  await page.keyboard.press("Control+z");
  await until((n) => hex(n[inst.id].fills[0].color) === "#1473E6" && n[inst.instance.componentId].library.version === "1", "one undo takes the whole update back");
  await poll(async () => (await rail.locator(".rail__badge--info").count()) >= 1, "…and the update is offered again", 10000);

  // The panels at their narrowest, and the modal on a small window.
  await page.keyboard.press("Escape");
  const handle = page.getByRole("separator", { name: "Resize left panel" });
  await handle.focus();
  for (let i = 0; i < 8; i++) await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("Alt+2");
  await page.locator(".assets").getByRole("region", { name: "Kit" }).waitFor();
  await shot(OUT, "libraries-13-assets-min-width");
  await page.getByRole("button", { name: "Layers", exact: true }).click();
  await page.locator(`.layer-row[data-id="${inst.id}"]`).click();
  await page.getByRole("group", { name: "Library update" }).getByText("Kit · version 2").waitFor();
  await shot(OUT, "libraries-14-update-row-min-width");
  await page.setViewportSize({ width: 820, height: 640 });
  await page.getByRole("button", { name: "Review update" }).click();
  await modal().getByText("Library · version 2").waitFor();
  await shot(OUT, "libraries-15-review-small-window");
  await modal().getByRole("tab", { name: "Libraries" }).click();
  await shot(OUT, "libraries-16-list-small-window");
  await page.setViewportSize({ width: 1440, height: 900 });

  // Swap library (Figma § 11): Kit 2 has a Button too; B swaps Kit for it — matched by name, one undo step.
  const lib2 = await (await page.request.post(`${BASE}/api/projects/${project.id}/files`, { data: { name: "Kit 2" } })).json();
  const b = await syncCommands(lib2.id, page);
  const one2 = async (cmd, args) => (await b.exec(cmd, args)).select[0];
  const v2 = async (name, x, color) => one2("frame.create", { x, y: 0, w: 140, h: 44, name, screen: false, fill: color });
  const mains2 = (await b.exec("component.createMultiple", { ids: [await v2("Tone=Blue", 0, "#0B5FFF"), await v2("Tone=Red", 180, "#C62828")] })).select;
  await b.exec("componentSet.combineAsVariants", { ids: mains2, name: "Button" });
  b.close();
  check((await publishAll(lib2.id)).version === 1, "Kit 2 publishes");
  await modal().locator(".lib-row", { hasText: "Kit" }).filter({ hasNotText: "Kit 2" }).first().click({ button: "right" }); // Q-03: library options live on right-click
  await page.getByRole("menuitem", { name: "Swap library…" }).click();
  await modal().getByText("Choose the library to use instead of Kit.", { exact: false }).waitFor();
  await shot(OUT, "libraries-17-swap-choose");
  // (Other runs' libraries may be listed too: Kit 2 of this run's project.)
  await modal().locator(".lib-row", { hasText: "Kit 2" }).filter({ hasText: project.name }).getByRole("button").first().click();
  await modal().getByRole("group", { name: "What swaps" }).getByText("Button", { exact: true }).waitFor();
  check(await modal().getByText(/^\d+ matched/).isVisible(), "the preview counts the matches");
  await modal().getByLabel("Swap default styles in instances").waitFor();
  await shot(OUT, "libraries-18-swap-preview");
  await modal().getByRole("button", { name: "Swap library", exact: true }).click();
  nodes = await until((n) => n[n[inst.id].instance.componentId]?.library?.fileKey === lib2.id, "Swap library moves the Button to Kit 2");
  check(hex(nodes[inst.id].fills[0].color) === "#0B5FFF", "the instance shows Kit 2's Button");
  await page.locator(".status-line", { hasText: "Swapped Kit for Kit 2" }).waitFor();
  check((await page.locator(".bui-toast").count()) === 0, "said on the status line, no toast");
  await shot(OUT, "libraries-19-swapped");
  await page.keyboard.press("Escape");
  await settled();
  await page.keyboard.press("Control+z");
  await until((n) => n[n[inst.id].instance.componentId]?.library?.fileKey === lib.id, "one undo takes the swap back");
  await page.keyboard.press("Alt+3");
  await modal().waitFor();

  // Remove the library: the Button stays.
  await modal().locator(".lib-row", { hasText: "Kit" }).filter({ hasNotText: "Kit 2" }).first().click({ button: "right" }); // Q-03: library options live on right-click
  await page.getByRole("menuitem", { name: "Remove library from file" }).click();
  nodes = await until((n) => !(n["0:0"].document?.libraries ?? []).length, "Remove library from file disables Kit");
  check(nodes[inst.id]?.kind === "instance" && !!nodes[inst.instance.componentId], "the Button and its main stay");
  await modal().getByRole("tab", { name: "Research" }).click();
  await modal().getByText("No research notes yet").waitFor();
  await shot(OUT, "libraries-12-research");
  await page.keyboard.press("Escape");

  // Kit: Assets ▸ right-click ▸ Hide when publishing moves Button to Hidden, and the publish
  // checklist leaves it out (with why).
  await open(lib.id);
  await page.keyboard.press("Alt+2");
  const own = page.locator(".assets").getByRole("listitem", { name: /^Button/ }).first();
  await own.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Hide when publishing" }).click();
  nodes = await until((n) => n[set]?.component?.hiddenFromPublishing === true, "Hide when publishing flags the set (library.setHidden)");
  await page.locator(".assets").getByRole("region", { name: "Hidden" }).getByRole("listitem", { name: /^Button/ }).waitFor();
  await shot(OUT, "libraries-20-assets-hidden");
  await page.keyboard.press("Alt+3");
  await modal().getByRole("button", { name: "Publish…" }).click();
  await modal().getByText("2 hidden from publishing").click();
  check((await modal().locator(".lib-hidden li", { hasText: "Button" }).count()) === 1, "the checklist lists Button as hidden from publishing");
  await shot(OUT, "libraries-21-publish-hidden");
  await page.keyboard.press("Escape");
  check(errors.length === 0, `no page errors (${errors.length})`);
} finally {
  a?.close();
  if (errors.length) console.error("page errors:\n" + errors.join("\n"));
  await browser.close();
}
