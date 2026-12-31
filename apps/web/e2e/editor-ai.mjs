// AI suggestions end to end against a real vangogh-server running the offline demo AI:
//   cargo run -p vangogh-server -- --workspace <tmp> --ai-demo
//   pnpm dev:web
//   node apps/web/e2e/editor-ai.mjs [screenshot-dir]
// Covers: quick prompt (⌘↵) → live progress → ghost (Before/After) → Accept → Undo; follow-ups in
// the same session; Visual edits ✨ → Reject; Stop; session list, rename, archive; reload.

import { BASE, center, helpers, launch, syncCommands, hex } from "./lib.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch();
// A-08: All sessions lives in the session switcher (the session name ▾).
const openAllSessions = async () => { await page.locator(".sess-head__switch").click(); await page.getByRole("menuitem", { name: /^All sessions/ }).click(); };
// Waits are upper bounds, not speed checks (e2e:perf has those): a demo run takes ~2 s, but on a
// loaded machine the debug server and the browser can take many times that.
page.setDefaultTimeout(30_000);
let fileId = "";
let projectId = "";
const { check, doc, until, frames, boxOf, shot, poll, colorAt, holdTimers, settled } = helpers(page, () => fileId);

/** Create fixtures through the local file socket. */
async function seed(id) {
  const { ws, exec } = await syncCommands(id, page);
  const screen = (await exec("frame.create", { device: "phone", name: "Login" })).select[0];
  await exec("node.setFill", { ids: [screen], color: "#FFFFFF" });
  await exec("text.create", { parent: screen, characters: "Welcome back", x: 24, y: 96, fontSize: 28, fontWeight: 600 });
  const email = (await exec("shape.createRectangle", { parent: screen, x: 24, y: 200, w: 345, h: 48, name: "Email field" })).select[0];
  await exec("node.setFill", { ids: [email], color: "#F2F3F5" });
  const button = (await exec("shape.createRectangle", { parent: screen, x: 24, y: 272, w: 345, h: 48, name: "Sign in button" })).select[0];
  await exec("node.setFill", { ids: [button], color: "#111111" });
  ws.close();
  return { screen, email, button };
}

const fillOf = (n) => n.fills[0]?.color;
const sessions = async () => (await (await page.request.get(`${BASE}/api/projects/${projectId}/sessions`)).json());
const reviewBar = page.locator(".review-bar");
// What the page said to the person (toasts, the status line), for the failure report: a toast may
// be gone by the time a wait times out.
const said = [];
page.on("console", (m) => m.text().startsWith("[said] ") && said.push(m.text().slice(7)));
await page.addInitScript(() => {
  const seen = new WeakSet();
  new MutationObserver(() => {
    for (const el of document.querySelectorAll(".bui-toast, .status-line")) {
      if (seen.has(el)) continue;
      seen.add(el);
      console.log(`[said] ${el.textContent}`);
    }
  }).observe(document, { childList: true, subtree: true });
});

try {
  const status = await (await page.request.get(`${BASE}/api/ai/status`)).json();
  check(status.available && status.provider === "demo", "the server runs the offline demo AI (--ai-demo)");
  const project = await (await page.request.post(`${BASE}/api/projects`, { data: { name: `AI ${Date.now() % 100000}` } })).json();
  projectId = project.id;
  const file = await (await page.request.post(`${BASE}/api/projects/${project.id}/files`, { data: { name: "Login" } })).json();
  fileId = file.id;
  const ids = await seed(fileId);

  // What the page sends on the sync socket (checked for the composer's images and scope).
  const sent = [];
  page.on("websocket", (ws) => ws.on("framesent", (f) => typeof f.payload === "string" && sent.push(f.payload)));
  await page.goto(`${BASE}/files/${fileId}`);
  await page.getByRole("tab", { name: "AI chat" }).click();
  await page.getByText("Saved", { exact: true }).waitFor();
  // 1A (S4.3): a file never used with AI opens on a fresh draft; the first send creates the session.
  await page.locator(".sess-empty").waitFor();
  check(await page.getByRole("region", { name: "New session", exact: true }).isVisible(), "a new file opens on a fresh session draft");
  check(await page.locator(".topbar__ai", { hasText: /ready|Choose agent/ }).isVisible(), "top bar shows the agent for AI chat (no demo runs on a real file)");
  await page.keyboard.press("Shift+1");
  await frames();
  await shot(OUT, "ai-01-empty");

  // ⌘↵ on the selected button → a run scoped to it, in a new session named after the prompt.
  const bc = center(await boxOf(ids.button));
  await page.keyboard.down("Control");
  await page.mouse.click(bc.x, bc.y);
  await page.keyboard.up("Control");
  await page.keyboard.press("Control+Enter");
  const qp = page.getByRole("dialog", { name: "Ask AI" });
  await qp.waitFor();
  check((await qp.innerText()).includes("Sign in button"), "quick prompt shows the selected layer");
  await qp.getByLabel("Prompt").fill("Make it blue #1473E6");
  await qp.getByLabel("Prompt").press("Enter");
  // (The demo run takes ~2 s: its working state is checked on a run that keeps working, below.)
  await page.locator(".sess-head__name", { hasText: "Make it blue #1473E6" }).waitFor();
  check(await qp.isHidden(), "quick prompt closes once the run starts");
  check(await page.locator(".msg--user", { hasText: "Make it blue" }).isVisible(), "the session view shows the prompt");

  // The suggestion: a ghost on the canvas, nothing applied yet.
  await reviewBar.locator("[data-state='review'], .review-bar__title").first().waitFor();
  await page.locator(".review-bar[data-state='review']").waitFor();
  check((await reviewBar.innerText()).includes("1 change"), "review bar counts the staged change");
  await page.locator(".cv-ai[data-kind='changed']").first().waitFor();
  check(await page.locator(".cv-ai[data-kind='changed']").count() === 1, "the changed layer gets a ghost outline");
  const ghost = page.locator(".cv-ai[data-kind='changed']");
  const initial = await boxOf(ids.button);
  for (const deltaY of [-80, 80]) {
    await page.locator("[data-canvas-root]").dispatchEvent("wheel", {
      clientX: Math.round(initial.x), clientY: Math.round(initial.y), ctrlKey: true, deltaY, bubbles: true, cancelable: true,
    });
    await frames();
    const drawn = await boxOf(ids.button);
    // Measure the path itself. Playwright's outer box includes the stroke.
    const outline = await ghost.evaluate((el) => el.getBoundingClientRect().toJSON());
    check(deltaY < 0 ? drawn.width > initial.width : Math.abs(drawn.width - initial.width) < 1, "zoom changes the preview scale and returns");
    const drift = Math.max(...["x", "y", "width", "height"].map((k) => Math.abs(outline[k] - drawn[k])));
    check(drift < 1, `the ghost follows the canvas through zoom (max drift ${drift}px)`);
  }
  // The button's colour as the canvas draws it (inside its left edge, clear of its corners).
  const bb = await boxOf(ids.button);
  const sceneFill = () => colorAt(bb.x + 10, bb.y + bb.height / 2);
  const shows = (rgb) => async () => (await sceneFill())?.every((v, i) => Math.abs(v - rgb[i]) <= 6);
  await poll(shows([20, 115, 230]), "After shows the suggested fill on the canvas");
  check(hex(fillOf((await doc())[ids.button])) === "#111111", "the live document is untouched until accepted");
  check(await page.locator(".topbar__pill", { hasText: /^1 suggestions? to review$/ }).isVisible(), "top bar shows 1 to review");
  await shot(OUT, "ai-03-review");
  await reviewBar.getByRole("radio", { name: "Before" }).click();
  await poll(shows([17, 17, 17]), "Before shows the original fill");
  await shot(OUT, "ai-04-before");
  await reviewBar.getByRole("radio", { name: "After" }).click();

  // S4.2 Decision Kit (C-01/A-09b): Reject is a raised secondary key, Accept the primary answer, both
  // one control high (32, 44 on a coarse pointer); nothing is focused for you.
  const [acceptBtn, rejectBtn] = [reviewBar.getByRole("button", { name: "Accept" }), reviewBar.getByRole("button", { name: "Reject" })];
  check((await rejectBtn.getAttribute("data-variant")) === "secondary" && (await acceptBtn.getAttribute("data-variant")) === "primary", "Reject is secondary, Accept primary");
  {
    const want = await page.evaluate(() => (matchMedia("(pointer: coarse)").matches ? 44 : 32));
    const [ah, rh] = [(await acceptBtn.boundingBox()).height, (await rejectBtn.boundingBox()).height];
    check(Math.abs(ah - want) < 0.5 && Math.abs(rh - want) < 0.5, `Accept and Reject are both ${want} px high (${ah}, ${rh})`);
  }
  check(!(await acceptBtn.evaluate((b) => b === document.activeElement)), "Accept doesn't hold the focus");
  // The commit window: Accept shows at once, with Undo in the one status line; nothing is sent yet.
  // It lasts 3 s (decisions.ts): held open while the checks look into it.
  const closeWindow = await holdTimers(3000);
  await acceptBtn.click();
  const line = page.locator(".status-line");
  await line.filter({ hasText: "Accepted 1 change" }).waitFor();
  await reviewBar.waitFor({ state: "detached" });
  await poll(shows([20, 115, 230]), "the canvas shows the accepted fill at once");
  check(hex(fillOf((await doc())[ids.button])) === "#111111", "…while nothing has reached the server yet");
  check((await page.locator(".bui-toast").count()) === 0, "no toast: the status line says it");
  await page.screenshot({ path: `${OUT}/int-ai-05a-commit-window.png` }); // (not `shot`: it waits for stillness, the window doesn't)
  // Undo inside the window cancels cleanly: the suggestion is back, nothing was sent.
  await line.getByRole("button", { name: "Undo" }).click();
  await line.filter({ hasText: "Undone. Nothing was applied; the suggestion is back." }).waitFor();
  await reviewBar.waitFor();
  await shot(OUT, "ai-05b-undone");
  await closeWindow();
  await page.waitForTimeout(500); // anything it still sent would have landed by now (nothing to poll for)
  await settled();
  check(hex(fillOf((await doc())[ids.button])) === "#111111", "Undo inside the window sends nothing");
  // Accept again and let the window pass → one undoable, attributed step.
  await reviewBar.getByRole("button", { name: "Accept" }).click();
  await until((n) => hex(fillOf(n[ids.button])) === "#1473E6" && n[ids.button].cornerRadius === 12, "Accept lands after the commit window", 30_000);
  await page.locator(".run-outcome[data-tone='success']").waitFor();
  await shot(OUT, "ai-05-applied");
  // Out of the panel without clicking the canvas (a click there changes the selection: an undo step, UF2.24).
  await page.evaluate(() => document.activeElement?.blur?.());
  await page.keyboard.press("Control+z");
  await until((n) => hex(fillOf(n[ids.button])) === "#111111", "⌘Z undoes the accepted suggestion in one step");

  // Follow-up in the same session (a question → an answer, no changes).
  const composer = page.getByLabel("Message");
  await composer.fill("What is this?");
  await composer.press("Enter");
  await page.locator(".msg--ai .msg__text", { hasText: "You asked" }).waitFor();
  let list = await sessions();
  check(list.length === 1 && list[0].runCount === 2, "the follow-up joined the same session");

  // P2.2.4b: the session shows how full its context window is, as of its last reply (the demo AI
  // reports usage and a 200k window); subscription usage stays in Settings ▸ AI.
  const meter = page.getByRole("meter", { name: "Context window" });
  const ctx = list[0].context;
  check(ctx?.window === 200000 && ctx.windowSource === "provider" && ctx.tokens > 0, `the session reports its context use (${JSON.stringify(ctx)})`);
  const pct = Math.round((ctx.tokens / ctx.window) * 100);
  const flat = async (l) => (await l.innerText()).replace(/\s+/g, " ").trim();
  // A-09: below 85 % the header keeps no meter; the share and used / window are the session menu's label.
  const kTokens = (n) => (n >= 1000 ? `${Math.round(n / 1000)}k` : `${Math.round(n)}`);
  const contextLabel = async (expected, what) => {
    await page.getByRole("button", { name: "Session actions" }).click();
    const label = page.getByRole("menu").locator(".bui-menu__label", { hasText: /^Context \d+\s% used · / });
    await label.waitFor();
    const text = (await flat(label)).replace(/\u00a0/g, " ");
    check(expected instanceof RegExp ? expected.test(text) : text === expected, `${what} ("${text}")`);
    await page.keyboard.press("Escape");
  };
  check(pct < 85, `the demo session is below 85 % (${pct} %)`);
  check((await meter.count()) === 0, "below 85 % the header shows no context meter");
  await contextLabel(`Context ${pct} % used · ${kTokens(ctx.tokens)} of 200k`, "the session menu shows % used and used / window");
  check(!(await page.locator(".sess-view, .ai-note").allInnerTexts()).join(" ").includes("Claude usage") && (await page.locator(".usage-meter").count()) === 0, "no usage warnings or usage meter in Sessions");
  check(await page.locator(".ctx-note").count() === 0, "no suggestion while the context is far from full");
  await shot(OUT, "ai-04a-context");

  // P2.2.2: a pasted image goes with the run (uploaded, then `images: [hash]`), and the scope
  // picker sends the page.
  await composer.focus();
  const pasteRed = () => page.evaluate(async () => {
    const c = document.createElement("canvas");
    c.width = c.height = 8;
    const ctx = c.getContext("2d");
    ctx.fillStyle = "#e33";
    ctx.fillRect(0, 0, 8, 8);
    const blob = await new Promise((r) => c.toBlob(r, "image/png"));
    const dt = new DataTransfer();
    dt.items.add(new File([blob], "red.png", { type: "image/png" }));
    document.querySelector(".composer textarea").dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
  });
  await pasteRed();
  const imgChips = page.getByLabel("Attached images");
  await imgChips.getByText("red.png").waitFor();
  check(true, "a pasted image becomes a chip (uploaded to the project)");
  await page.getByRole("button", { name: /^What the AI may change/ }).click();
  await page.getByRole("menuitemradio", { name: "This page" }).click();
  await shot(OUT, "ai-04b-image-chip");
  const before = sent.length;
  await composer.fill("What is in this picture?");
  await composer.press("Enter");
  await page.locator(".msg--ai .msg__text", { hasText: "You asked" }).nth(1).waitFor();
  const runMsg = sent.slice(before).map((t) => JSON.parse(t)).find((m) => m.type === "ai.run");
  const pageId = Object.values(await doc()).find((n) => n.kind === "page").id;
  check(runMsg?.images?.length === 1 && /^[0-9a-f]{16,}$/.test(runMsg.images[0]) && JSON.stringify(runMsg.scope) === JSON.stringify([pageId]), `…and goes with the run as a blob hash, scoped to the page (${JSON.stringify({ images: runMsg?.images, scope: runMsg?.scope })})`);
  check((await imgChips.count()) === 0, "…and the chip goes once sent");
  await page.getByRole("button", { name: /^What the AI may change/ }).click();
  await page.getByRole("menuitemradio", { name: "Whole file" }).click();

  // Visual edits ✨ → a scoped run → Reject from the session card.
  await page.locator("[data-canvas-root]").click({ position: { x: 40, y: 400 } });
  await page.keyboard.press("e");
  const ec = center(await boxOf(ids.email));
  await page.mouse.click(ec.x, ec.y);
  await page.getByLabel("Describe the change for AI").fill("Use #2D9D78");
  await page.getByLabel("Describe the change for AI").press("Enter");
  await page.locator(".run-card[data-status='review']").waitFor();
  check(list.length === 1 && (await sessions())[0].runCount === 4, "Visual edits ✨ goes to the active session");
  await page.locator(".run-card[data-status='review']").getByRole("button", { name: "Reject" }).click();
  await page.locator(".run-outcome", { hasText: "Rejected" }).waitFor();
  check(hex(fillOf((await doc())[ids.email])) === "#F2F3F5", "Reject leaves the document unchanged");
  await page.keyboard.press("Escape");
  await page.keyboard.press("v");

  // A run while it works ("Keep working …": the demo AI reads the layers, then works until stopped,
  // so nothing here races it): progress, its scope, Stop.
  const untouched = JSON.stringify(await doc());
  const bc2 = center(await boxOf(ids.button));
  await page.keyboard.down("Control");
  await page.mouse.click(bc2.x, bc2.y);
  await page.keyboard.up("Control");
  await page.keyboard.press("Control+Enter");
  await qp.getByLabel("Prompt").fill("Keep working on it");
  await qp.getByLabel("Prompt").press("Enter");
  await reviewBar.locator("text=AI is working").waitFor();
  check(await page.locator(".cv-ai[data-kind='scope']").count() === 1, "the run's scope is outlined on the canvas");
  check(await page.locator(".topbar__ai", { hasText: "1 active run" }).isVisible(), "top bar shows the running run");
  // Stop is one stable element while the run streams its progress (it must not re-mount per update).
  const stop = page.locator(".composer").getByRole("button", { name: "Stop" });
  const stopEl = await stop.elementHandle();
  // A-08: finished steps fold into the run's details; the live operation shows on its own line.
  const working = page.locator(".msg--ai").last();
  const outline = working.locator(".msg__live, .step", { hasText: "Read the layers" });
  await outline.or(working.locator(".steps__toggle")).first().waitFor();
  if (!(await outline.count())) await working.locator(".steps__toggle").click();
  await outline.first().waitFor();
  // A finished step keeps the raw tool name in its tooltip (the live line names only the operation).
  const raw = await outline.first().evaluate((el) => (el.classList.contains("step") ? el.getAttribute("title") ?? "" : "get_outline (live)"));
  check(raw.includes("get_outline"), `the friendly step keeps the raw tool name in its title ("${raw}")`);
  await shot(OUT, "ai-02-working");
  check(await stopEl.evaluate((el) => el.isConnected), "Stop stays the same element while the run streams");
  await stop.click();
  await page.locator(".run-outcome", { hasText: "Stopped" }).last().waitFor();
  check(JSON.stringify(await doc()) === untouched, "Stop discards the run");
  await page.keyboard.press("Escape");
  await shot(OUT, "ai-06-transcript");

  // P2.2.4b: past 85 % the session suggests continuing in a new one (the server's numbers are
  // raised to 87 % here, as a long conversation's would be), the list shows the share, and
  // "New session" opens an empty session in the same project.
  const nearlyFull = async (route) => {
    if (route.request().method() !== "GET") return route.continue();
    const res = await route.fetch();
    const body = await res.json();
    const raise = (s) => (s?.context ? { ...s, context: { ...s.context, tokens: Math.round(s.context.window * 0.87) } } : s);
    await route.fulfill({ response: res, json: Array.isArray(body) ? body.map(raise) : raise(body) });
  };
  await page.route(`**/api/projects/${projectId}/sessions**`, nearlyFull);
  await page.reload();
  await page.getByText("Saved", { exact: true }).waitFor();
  const note = page.locator(".ctx-note");
  await note.waitFor();
  check((await flat(note)).includes("This conversation's context is 87 % full. Continue in a new session to keep answers sharp."), "past 85 %, the session suggests continuing in a new one");
  check((await meter.getAttribute("data-full")) !== null, "…and the meter turns red (S4.3: no amber step)");
  // The meter carries the share; used / window is its tooltip's first line; % used and % left its value text.
  check((await flat(meter)) === "87 %", `the header meter shows the share ("${await flat(meter)}")`);
  await meter.focus();
  await page.locator(".bui-tooltip", { hasText: "Context window · 174k / 200k" }).filter({ hasText: "As of the last reply" }).waitFor();
  check(true, "…with used / window and how to read it in its tooltip");
  await meter.blur();
  check((await meter.getAttribute("aria-valuetext")) === "87% used, 13% left", "…with % used and % left");
  check(await meter.locator(".ctx-meter__fill").evaluate(el => {
    const danger = document.createElement("span");
    danger.style.color = "var(--ui-danger)";
    el.append(danger);
    const expected = getComputedStyle(danger).color;
    danger.remove();
    return getComputedStyle(el).backgroundColor === expected;
  }), "…in the danger hue");
  await shot(OUT, "ai-06a-context-full");
  // S4.3 "Continue in new session": a new draft with an editable handoff card — the AI's summary
  // of the session plus the facts vanGogh recorded.
  await note.getByRole("button", { name: "Continue in new session" }).click();
  const card = page.getByRole("region", { name: "Handoff to the new session" });
  const cardText = card.getByLabel("Handoff (edit before sending)");
  await cardText.waitFor();
  const handoffValue = await cardText.inputValue();
  check(handoffValue.includes("(Demo AI) Handoff") && handoffValue.includes("What vanGogh recorded:\n- Files: Login"), "the handoff card has the AI's summary and vanGogh's facts");
  check((await flat(card)).includes("Continues “Make it blue #1473E6”"), "…and names the session it continues");
  await page.getByRole("region", { name: "New session", exact: true }).waitFor();
  check(await page.locator(".sess-empty").isVisible() && (await meter.count()) === 0, "…in an empty new session");
  await shot(OUT, "ai-06c-handoff-card");
  await card.getByRole("button", { name: "Don't continue: start fresh" }).click();
  check((await card.count()) === 0, "the card can be dropped (a fresh session instead)");
  await openAllSessions();
  const fullRow = page.locator(".sess-row", { hasText: "Make it blue" });
  await fullRow.waitFor();
  check((await flat(fullRow)).includes("87 % context"), "the session list shows the share once it is high");
  await shot(OUT, "ai-06b-context-list");
  await fullRow.click();
  await note.getByRole("button", { name: "Dismiss" }).click();
  check(await note.count() === 0, "the suggestion can be dismissed");
  await openAllSessions();
  await fullRow.click();
  check(await note.count() === 0, "…and stays dismissed for that session");
  // A session refresh from the last click can still be inside fetch().
  // Finish this page's only fixture route before reload cancels its request.
  await page.unrouteAll({ behavior: "wait" });
  await page.reload();
  await page.getByText("Saved", { exact: true }).waitFor();
  await note.waitFor({ state: "detached" });
  await contextLabel(/^Context \d+ % used · \S+ of 200k$/, "below 85 % again, the share is in the session menu");
  check(await meter.count() === 0, "…and the header meter steps aside");
  check(await note.count() === 0, "below 85 % again (e.g. after a compaction), no suggestion");

  // Session list: state, rename, archive; it all persists across a reload.
  await openAllSessions();
  const row = page.locator(".sess-row", { hasText: "Make it blue" });
  await row.waitFor();
  check((await row.innerText()).includes("5 runs"), "the session row summarizes its runs");
  await row.click();
  // Rename from the session menu, typing (H1 U6: the menu took focus back as it closed, ending the rename).
  await page.getByRole("button", { name: "Session actions" }).click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  await page.keyboard.type("Login polish");
  await page.keyboard.press("Enter");
  await page.locator(".sess-head__name", { hasText: "Login polish" }).waitFor();
  await page.reload();
  await page.getByText("Saved", { exact: true }).waitFor();
  await page.locator(".sess-head__name", { hasText: "Login polish" }).waitFor();
  check(await page.locator(".msg--user").count() === 5, "the transcript reloads from the project folder");
  check(await page.locator(".run-outcome[data-tone='success']").count() === 1, "the applied run keeps its outcome after a reload");
  // Fork from the first answer: a new session with that history, continuing from there.
  const firstAi = page.locator(".msg--ai").first();
  await firstAi.locator(".steps__toggle").click(); // A-08: Fork lives in the run's details
  await firstAi.getByRole("button", { name: "Fork from here" }).click();
  await page.locator(".sess-head__name", { hasText: "Login polish (fork)" }).waitFor();
  // (The name shows first; the forked transcript follows with its own fetch: wait for it.)
  await page.locator(".sess-fork-divider").waitFor();
  check(true, "a fork shows where it branches");
  check(await page.locator(".msg[data-history]").count() === 2, "a fork shows the inherited run as read-only history");
  await shot(OUT, "ai-07-fork");
  await page.getByRole("button", { name: "Session actions" }).click();
  await page.getByRole("menuitem", { name: "Archive" }).click();
  await page.getByRole("button", { name: /Archived \(1\)/ }).waitFor();
  list = await sessions();
  check(list.find((x) => x.name === "Login polish (fork)")?.archived === true && list.find((x) => x.name === "Login polish")?.archived === false, "Archive persists (the original stays)");
  await shot(OUT, "ai-08-archived");

  // P2.2.5: after more runs (a new session from the composer), the panel still lists every
  // session on disk, and nothing failed to render.
  await page.getByRole("button", { name: "New", exact: true }).click();
  await page.getByRole("menuitem", { name: "New session" }).click();
  await page.getByRole("region", { name: "New session", exact: true }).waitFor();
  check((await page.locator(".ctx-strip").count()) === 0 && (await meter.count()) === 0, "a fresh session reserves no space for unavailable telemetry");
  const composerBottom = () => composer.evaluate(el => el.getBoundingClientRect().bottom);
  const pendingBottom = await composerBottom();
  await shot(OUT, "ai-08a-context-pending");
  await composer.fill("I want the sign in page more like iOS");
  await composer.press("Enter");
  await page.locator(".run-card[data-status='review']").waitFor();
  await page.locator(".run-card[data-status='review']").getByRole("button", { name: "Reject" }).click();
  await page.locator(".run-outcome", { hasText: "Rejected" }).waitFor();
  await contextLabel(/^Context \d+ % used · \S+ of 200k$/, "…then the number after the reply (in the session menu)");
  check((await meter.count()) === 0, "…with no header meter below 85 %");
  check(Math.abs((await composerBottom()) - pendingBottom) < 0.5, "the first measurement keeps the composer anchored");
  await openAllSessions();
  list = await sessions();
  const active = list.filter((x) => !x.archived);
  await page.waitForFunction((n) => document.querySelectorAll(".sess-list .sess-row:not(.sess-row--skeleton)").length === n, active.length);
  check(active.length === 2, "the panel lists every active session after another run");
  check(await page.locator(".render-error").count() === 0, "no part of the editor failed to render");
  // The project page's Sessions tab lists them too and opens one in the editor.
  await page.goto(`${BASE}/projects/${projectId}`);
  await page.getByRole("tab", { name: "Sessions" }).click();
  const prow = page.locator(".psess-row", { hasText: "I want the sign in page" });
  await prow.waitFor();
  check(await page.locator(".psess-row").count() === active.length, "Project ▸ Sessions lists the project's sessions");
  const ptext = await prow.innerText();
  check(ptext.includes("1 run") && ptext.includes("Idle"), "a project session row summarizes its state");
  await shot(OUT, "ai-09-project-sessions");
  await prow.locator(".psess-row__open").click();
  await page.locator(".sess-head__name", { hasText: "I want the sign in page" }).waitFor();
  check(page.url().includes(`/files/${fileId}`), "a project session opens in its file");

  // A project deep link names a session. A later session choice takes its
  // place in that entry, including after navigating away, Back and reload.
  const original = new URL(page.url()).searchParams.get("session");
  const switchTo = async (name) => {
    await openAllSessions();
    await page.locator(".sess-row:not([data-archived])", { hasText: name }).click();
    await page.locator(".sess-head__name", { hasText: name }).waitFor();
  };
  await composer.fill("Unsent first");
  await switchTo("Login polish");
  check((await composer.inputValue()) === "", "a second conversation starts with its own draft");
  await page.locator(".screen-header__name", { hasText: "Login" }).click();
  await page.getByRole("button", { name: "Add to request" }).click();
  await page.getByRole("menuitem", { name: /^Attach / }).click();
  const chip = page.locator(".composer__scope[data-removable]", { hasText: "Login" });
  await chip.waitFor();
  await composer.fill("Unsent second");
  await pasteRed();
  await imgChips.getByText("red.png").waitFor();
  const chosen = active.find((s) => s.name === "Login polish").id;
  check(original && original !== chosen && new URL(page.url()).searchParams.get("session") === chosen, "session switch updates the deep link");
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.getByRole("menu").getByRole("menuitem").first().click(); // the file's project (C-02 897:310)
  await page.getByRole("tab", { name: "Sessions" }).waitFor();
  await page.goBack();
  const checkChosen = async (navigation) => {
    await page.locator(".sess-head__name", { hasText: "Login polish" }).waitFor();
    await chip.waitFor();
    await imgChips.getByText("red.png").waitFor();
    check((await composer.inputValue()) === "Unsent second", navigation + " restores the chosen draft and references");
  };
  await checkChosen("Back");
  await page.reload();
  await checkChosen("Reload");
  check(!await page.evaluate(() => JSON.stringify(localStorage).includes("Unsent second")), "unsent text stays out of shared preferences");
  await switchTo("I want the sign in page");
  check((await composer.inputValue()) === "Unsent first" && await page.locator(".composer__scope[data-removable]").count() === 0, "the first draft stays independent of the second");
  await composer.fill("");

  // S4.3 session organization. 1A: a file never used with AI opens on a fresh draft, with the
  // "continue a session" list (3A) above the composer and "All sessions (n)".
  const other = await (await page.request.post(`${BASE}/api/projects/${projectId}/files`, { data: { name: "Second" } })).json();
  await page.goto(`${BASE}/files/${other.id}`);
  await page.getByText("Saved", { exact: true }).waitFor();
  const contList = page.getByRole("group", { name: "Continue a session" });
  await contList.waitFor();
  check(await page.getByRole("region", { name: "New session", exact: true }).isVisible() && (await page.locator(".sess-head__switch", { hasText: /^New session/ }).count()) === 1, "1A: a new file opens on a fresh draft");
  const contRows = contList.locator(".cont-row");
  check((await contRows.count()) >= 1 && (await contRows.count()) <= 3, `3A: at most 3 sessions to continue (${await contRows.count()})`);
  check((await contList.getByRole("button", { name: /^All sessions \(\d+\)$/ }).count()) === 1, "…with All sessions (n)");
  await shot(OUT, "ai-10a-continue-list");
  // The first send collapses the list into "Switch session ▾" in the header.
  await composer.fill("What is here?");
  await composer.press("Enter");
  await page.locator(".msg--ai .msg__text", { hasText: "You asked" }).waitFor();
  check((await contList.count()) === 0, "after the first send the continue list collapses…");
  await page.locator(".sess-head__switch", { hasText: "What is here?" }).click();
  await page.getByRole("menuitem", { name: "All sessions" }).waitFor();
  check((await page.getByRole("menuitem", { name: "New session" }).count()) === 1, "…into Switch session ▾ in the header");
  await shot(OUT, "ai-10b-switch-session");
  await page.keyboard.press("Escape");
  // 2A: a file used with AI opens on its last session, read from the run history (not a pick
  // remembered in this browser: forget those first).
  await page.evaluate(() => localStorage.removeItem("vangogh.editor"));
  await page.goto(`${BASE}/files/${fileId}`);
  await page.getByRole("tab", { name: "AI chat" }).click();
  await page.getByText("Saved", { exact: true }).waitFor();
  await page.locator(".sess-head__name", { hasText: "I want the sign in page" }).waitFor();
  check(true, "2A: a file used with AI opens on its last session");

  // Continue in new session, sent: the edited handoff seeds a new session, linked both ways.
  await page.getByRole("button", { name: "Session actions" }).click();
  await page.getByRole("menuitem", { name: "Continue in new session" }).click();
  await cardText.waitFor();
  await cardText.fill("Keep the sign in page calm and iOS-like.");
  await composer.fill("Carry on?");
  await composer.press("Enter");
  await page.locator(".sess-head__name", { hasText: "Carry on?" }).waitFor();
  await page.locator(".sess-fork-divider[data-continuity='from']", { hasText: "Continues “I want the sign in page" }).waitFor();
  list = await sessions();
  const cont = list.find((x) => x.name === "Carry on?");
  const src = list.find((x) => x.id === cont?.continuedFrom);
  check(!!src && src.continuedIn === cont.id && src.name.startsWith("I want the sign in page"), "the new session and the full one are linked both ways");
  await shot(OUT, "ai-10c-continued");

  check(errors.length === 0, `no console errors${errors.length ? `: ${errors.join(" | ")}` : ""}`);
  console.log("\nAI e2e passed");
} catch (e) {
  console.error(e.message ?? e);
  await page.screenshot({ path: `${OUT}/int-ai-failure.png` }).catch(() => {});
  if (errors.length) console.error("console errors:", errors);
  if (said.length) console.error("the page said:", said);
  process.exitCode = 1;
} finally {
  await browser.close();
}
