// File-wide Review list: a suggestion as layers and properties (before → after), accepting one
// property, a conflict when someone edits a suggested property, rejecting the rest.
// Needs `vangogh-server --ai-demo` + `pnpm dev:web`.   node apps/web/e2e/editor-review.mjs [screenshot-dir]

import { BASE, center, helpers, launch, syncCommands, hex } from "./lib.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch({ demo: true });
page.setDefaultTimeout(30_000);
let fileId = "";
const { check, exec, until, frames, boxOf, shot, poll, holdTimers, holdToConfirm, settled } = helpers(page, () => fileId);

async function seed(id) {
  const { ws, exec } = await syncCommands(id, page);
  const screen = (await exec("frame.create", { device: "phone", name: "Login" })).select[0];
  await exec("node.setFill", { ids: [screen], color: "#FFFFFF" });
  const button = (await exec("shape.createRectangle", { parent: screen, x: 24, y: 272, w: 345, h: 48, name: "Sign in button" })).select[0];
  await exec("node.setFill", { ids: [button], color: "#111111" });
  const other = (await exec("frame.create", { device: "phone", name: "Settings", x: 500, y: 0 })).select[0];
  ws.close();
  return { screen, button, other };
}

try {
  const project = await (await page.request.post(`${BASE}/api/projects`, { data: { name: `Review ${Date.now() % 100000}` } })).json();
  const file = await (await page.request.post(`${BASE}/api/projects/${project.id}/files`, { data: { name: "Login" } })).json();
  fileId = file.id;
  const ids = await seed(fileId);
  await page.goto(`${BASE}/files/${fileId}`);
  await page.getByText("Saved", { exact: true }).waitFor();
  await page.keyboard.press("Shift+1");
  await frames();

  // A suggestion with two property changes on the button.
  const bc = center(await boxOf(ids.button));
  await page.mouse.click(bc.x, bc.y);
  await page.keyboard.press("Control+Enter");
  const qp = page.getByRole("dialog", { name: "Ask AI" });
  await qp.getByLabel("Prompt").fill("Make it blue #1473E6");
  await qp.getByLabel("Prompt").press("Enter");
  await page.locator(".topbar__pill", { hasText: /^1 suggestions? to review$/ }).waitFor();

  // 1. The Review list shows the layer and its properties, before → after.
  await page.locator(".topbar__pill", { hasText: /^1 suggestions? to review$/ }).click();
  const panel = page.getByRole("complementary", { name: "Review AI suggestions" });
  await panel.waitFor();
  const layer = panel.locator(".rv-layer", { hasText: "Sign in button" });
  await layer.waitFor();
  const fillRow = layer.locator(".rv-prop", { hasText: "Fill" });
  check((await fillRow.innerText()).includes("#111111") && (await fillRow.innerText()).includes("#1473E6"), "the fill row shows #111111 → #1473E6");
  check((await layer.locator(".rv-prop", { hasText: "Corner radius" }).count()) === 1, "the corner radius change is listed too");
  await shot(OUT, "review-01-list");

  // 2. Accept only the fill: it lands; the radius stays suggested.
  await fillRow.hover();
  await fillRow.locator(".rv-prop__pick").click();
  await fillRow.getByRole("button", { name: "Accept fill" }).click();
  await until((n) => hex(n[ids.button].fills[0].color) === "#1473E6" && n[ids.button].cornerRadius === 0, "accepting the fill row applies just the fill (after the commit window)", 8000);
  await layer.locator(".rv-prop", { hasText: "Fill" }).waitFor({ state: "detached" });
  check((await layer.locator(".rv-prop").count()) === 1, "only the radius is left to review");

  // 3. Edit the suggested property yourself → it's flagged as a conflict.
  // The local conflict can appear before the locked revision check finishes.
  // Hold that real response until we have checked the disabled controls.
  await panel.getByText(/Partially accepted/).waitFor();
  const conflicts = `**/api/files/${fileId}/runs/*/conflicts`;
  const release = Promise.withResolvers();
  await page.route(conflicts, async (route) => {
    await release.promise;
    await route.continue();
  }, { times: 1 });
  const checking = page.waitForRequest(conflicts);
  await exec("node.setCornerRadius", { ids: [ids.button], radius: 4 });
  const radius = panel.locator(".rv-prop", { hasText: "Corner radius" });
  const keep = radius.getByRole("button", { name: /Keep mine/ });
  try {
    await checking;
    await panel.locator(".rv-prop[data-conflict]").waitFor();
    check(await keep.isDisabled(), "the conflict is visible but cannot be resolved against an unchecked revision");
    await keep.focus();
    await page.keyboard.press("Enter");
    check(await keep.evaluate((el) => el === document.activeElement), "Enter during the check leaves focus on the pending decision");
  } finally {
    release.resolve();
  }
  await poll(() => keep.isEnabled(), "Keep mine is enabled after the current revision is verified");
  check((await panel.locator(".rv-run__conflicts").innerText()).includes("has newer edits"), "a conflict names the layer edited since the suggestion");
  await shot(OUT, "review-02-conflict");

  // 4. Reject the rest: the review list empties; the run ends as applied (part was accepted).
  await radius.hover();
  check((await radius.getByRole("button", { name: "Accept corner radius" }).count()) === 0, "the conflicting radius cannot replace your edit");
  // C-01: a single change has no bulk footer; no Accept anywhere in the panel may be live over the edit.
  check(await panel.getByRole("button", { name: /^(Hold to )?accept/i }).evaluateAll((els) => els.every((el) => el.disabled || el.getAttribute("aria-disabled") === "true")), "nothing can be accepted over a newer edit");
  check(await keep.evaluate((el) => el === document.activeElement), "Keep mine retains keyboard focus after verification");
  await page.keyboard.press("Enter");
  await panel.getByText("Nothing to review").waitFor();
  const doc = await (await page.request.get(`${BASE}/api/files/${fileId}/document`)).json();
  check(doc.nodes[ids.button].cornerRadius === 4, "rejecting keeps your own edit");
  check((await page.locator(".topbar__pill", { hasText: "to review" }).count()) === 0, "nothing is left to review");

  // 5. A destructive suggestion (S4.2 Decision Kit) on the review bar and the session card: its
  // answers are Reject | Review — never a one-click Accept — and Review opens the Review panel on it.
  await page.getByRole("button", { name: "Close review" }).click();
  await panel.waitFor({ state: "detached" });
  await page.keyboard.press("Shift+1");
  await frames();
  await page.locator(".screen-header", { hasText: "Login" }).first().click();
  await page.locator(".screen-header", { hasText: "Settings" }).first().click({ modifiers: ["Shift"] });
  await page.keyboard.press("Control+Enter");
  await qp.getByLabel("Prompt").fill("Delete the screens");
  await qp.getByLabel("Prompt").press("Enter");
  await page.locator(".topbar__pill", { hasText: /^1 suggestions? to review$/ }).waitFor();
  const bar = page.getByRole("region", { name: "AI suggestion" });
  const card = page.locator(".run-card[data-status=review]").last();
  for (const [where, el] of [["review bar", bar], ["session card", card]]) {
    // A-08: the transcript card leads with "Review changes"; the review bar keeps "Review".
    await el.getByRole("button", { name: where === "session card" ? "Review changes" : "Review", exact: true }).waitFor();
    const reject = await el.getByRole("button", { name: "Reject", exact: true }).isVisible();
    const accepts = await el.getByRole("button", { name: /accept/i }).count();
    check(reject && accepts === 0, `the ${where} answers the destructive run with Reject | Review, no Accept`);
  }
  await shot(OUT, "review-03a-gated-answers");
  await bar.getByRole("button", { name: "Review", exact: true }).click();
  await panel.waitFor();
  const gated = panel.locator(".rv-run", { hasText: "Deletes 2 screens" });
  await gated.waitFor();
  await poll(() => gated.evaluate((el) => el.hasAttribute("data-reviewing") && el.contains(document.activeElement)), "Review opens the Review panel on that run, its first change focused");
  await shot(OUT, "review-03b-gated-review");
  check((await gated.locator('.rv-layer[data-kind="removed"]').count()) >= 2, "the review lists multiple deletions");
  const line = page.locator(".status-line");
  const closeWindow = await holdTimers(3000); // the time to undo it (decisions.ts)
  await holdToConfirm(gated.getByRole("button", { name: /^Hold to accept all/ }));
  await gated.waitFor({ state: "detached" });
  await line.getByRole("button", { name: "Undo" }).click();
  await gated.waitFor();
  await closeWindow();
  await page.waitForTimeout(500); // anything it still sent would have landed by now (nothing to poll for)
  await settled();
  await until((n) => !!n[ids.screen] && !!n[ids.button] && !!n[ids.other], "Undo cancels the entire deletion batch before it commits");

  // One keyboard hold accepts every deletion; one normal Undo restores the whole batch.
  await holdToConfirm(gated.getByRole("button", { name: /^Hold to accept all/ }), "keyboard");
  await panel.getByText("Nothing to review").waitFor();
  await until((n) => !n[ids.screen] && !n[ids.button] && !n[ids.other], "Accept all deletes both screens and their children in one decision", 8000);
  await page.evaluate(() => document.activeElement instanceof HTMLElement && document.activeElement.blur());
  await page.keyboard.press("Control+z");
  await until((n) => !!n[ids.screen] && !!n[ids.button] && !!n[ids.other], "one Undo restores every accepted deletion");
  await shot(OUT, "review-04-batch-undone");

  // 6. A second tab edits a descendant of a proposed deletion. Keep that
  // subtree intact, accept the independent deletion, then undo just the run.
  const second = await page.context().newPage();
  second.on("pageerror", (e) => errors.push(String(e)));
  second.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  await second.goto(`${BASE}/files/${fileId}?node=${encodeURIComponent(ids.button)}`);
  await second.getByText("Saved", { exact: true }).waitFor();
  await page.getByRole("button", { name: "Close review" }).click();
  await page.keyboard.press("Shift+1");
  await frames();
  await page.locator(".screen-header", { hasText: "Login" }).first().click();
  await page.locator(".screen-header", { hasText: "Settings" }).first().click({ modifiers: ["Shift"] });
  await page.keyboard.press("Control+Enter");
  await qp.getByLabel("Prompt").fill("Delete both screens");
  await qp.getByLabel("Prompt").press("Enter");
  await bar.getByRole("button", { name: "Review", exact: true }).click();
  await gated.waitFor();
  await second.keyboard.press("Shift+ArrowRight");
  await until((n) => n[ids.button].transform.e === 34, "a concurrent tab nudges the child while the suggestion is pending");
  await gated.getByText(/proposed deletion includes a layer edited/).waitFor();
  await holdToConfirm(gated.getByRole("button", { name: /^Hold to accept other/ }));
  await until((n) => !!n[ids.screen] && n[ids.button].transform.e === 34 && !n[ids.other],
    "structural review protects the edited child and applies only the independent deletion", 8000);
  await panel.getByText(/Partially accepted/).waitFor();
  await panel.getByRole("button", { name: /Keep mine · Reject changes to Login/ }).click();
  await page.getByRole("button", { name: "Close review" }).click();
  await page.getByRole("tab", { name: "AI chat" }).click();
  const latest = page.locator('.msg--ai').last();
  await latest.getByRole("button", { name: "Undo run" }).click();
  await until((n) => !!n[ids.other] && n[ids.button].transform.e === 34, "Undo run restores the accepted part without reverting the other tab’s edit");
  await latest.getByText(/Undone on the canvas/).waitFor();
  await second.close();

  // 7. Losing the original selection never silently targets the whole file.
  // Explicit retargeting runs the original prompt in Suggest with the new selection.
  await page.keyboard.press("Shift+1");
  await frames();
  const target = center(await boxOf(ids.button));
  await page.mouse.click(target.x, target.y);
  await page.keyboard.press("Control+Enter");
  await qp.getByLabel("Prompt").fill("Make it red #dd0000");
  await qp.getByLabel("Prompt").press("Enter");
  await page.locator(".topbar__pill", { hasText: /^1 suggestions? to review$/ }).click();
  await panel.locator(".rv-scope").filter({ hasText: /^Scope · Sign in button$/ }).waitFor();
  await panel.getByRole("button", { name: "Changed Sign in button", exact: true }).waitFor();
  await exec("node.delete", { ids: [ids.button] });
  await panel.getByText("The original layer was removed.").waitFor();
  const retarget = panel.getByRole("button", { name: "Retry on selection" });
  check(await retarget.isDisabled(), "retargeting waits for an explicit replacement");
  await page.locator(".screen-header", { hasText: "Settings" }).first().click();
  await panel.getByText(/Replace the entire scope with “Settings”/).waitFor();
  await retarget.click();
  await page.locator(".topbar__pill", { hasText: /^2 suggestions? to review$/ }).waitFor();
  const retried = panel.locator('.rv-run[data-reviewing]');
  await retried.locator(".rv-scope").filter({ hasText: /^Scope · Settings$/ }).waitFor();
  await retried.locator('.rv-layer[data-kind="added"]').waitFor(); // the demo creates text on an empty screen
  const afterRetry = await (await page.request.get(`${BASE}/api/files/${fileId}/document`)).json();
  check(!afterRetry.nodes[ids.button] && !!afterRetry.nodes[ids.other], "the new proposal keeps the original deleted target absent");
  check(errors.length === 0, `no console errors${errors.length ? `: ${errors.join(" | ")}` : ""}`);
  console.log("\nREVIEW PASSED");
} catch (e) {
  console.error(e.message ?? e);
  await page.screenshot({ path: `${OUT}/int-review-failure.png` }).catch(() => {});
  if (errors.length) console.error("console errors:", errors);
  process.exitCode = 1;
} finally {
  await browser.close();
}
