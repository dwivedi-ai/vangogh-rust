// A destructive edit and several batches of new siblings in one agent run.
// Run against a disposable server with bash scripts/test-project-journeys.sh e2e:large-review.
import assert from "node:assert/strict";
import { BASE, helpers, launch, syncCommands } from "./lib.mjs";

const { browser, page, errors } = await launch({ demo: true });
const post = async (path, data) => {
  const response = await page.request.post(BASE + "/api/" + path, { data });
  if (!response.ok()) throw Error(await response.text());
  return response.json();
};
try {
  const project = await post("projects", { name: "Large review " + Date.now() });
  const file = await post(`projects/${project.id}/files`, { name: "Batch changes" });
  const { doc, until, holdToConfirm } = helpers(page, () => file.id);
  const { exec, close } = await syncCommands(file.id, page);
  const create = async name => (await exec("frame.create", { device: "phone", name })).select[0];
  const old = await create("Old screen");
  const target = await create("New screen");
  close();
  const before = await doc();
  await page.goto(BASE + "/files/" + file.id);
  await page.getByText("Saved", { exact: true }).waitFor();
  const path = `files/${file.id}/runs`;
  const { runId } = await post(path, { prompt: "Replace the old screen with a grid", scope: [old, target], agent: { name: "fixture" } });
  const call = async (name, input) => {
    const { results: [result] } = await post(`${path}/${runId}/calls`, { calls: [{ name, input }] });
    assert(result.ok, result.result);
  };
  await call("node_delete", { ids: [old] });
  for (let batch = 0; batch < 3; batch++) {
    const markup = Array.from({ length: 600 }, (_, i) =>
      `<Rect x=${i % 30 * 12} y=${batch * 240 + Math.floor(i / 30) * 12} w=8 h=8 fill="#1473E6"/>`).join("");
    await call("markup_apply", { parent: target, markup });
  }
  await post(`${path}/${runId}/finish`, { summary: "Replaced the old screen with a grid" });
  await page.locator(".topbar__pill", { hasText: /^1 suggestions? to review$/ }).click();
  const panel = page.getByRole("complementary", { name: "Review AI suggestions" });
  const accept = panel.getByRole("button", { name: /^Hold to accept all/ });
  await accept.waitFor();
  assert.equal(await panel.locator(".rv-layer").count(), 40);
  assert.deepEqual(await doc(), before);
  await holdToConfirm(accept);
  await panel.getByText("Nothing to review").waitFor();
  await until(nodes => !nodes[old] && Object.values(nodes).filter(n => n.parent === target).length === 1800,
    "one hold commits all 1,801 changes", 30000);
  await page.evaluate(() => document.activeElement.blur());
  await page.keyboard.press("Control+z");
  await until(nodes => !!nodes[old], "one undo restores the deleted screen", 15000);
  assert.deepEqual(await doc(), before);
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
