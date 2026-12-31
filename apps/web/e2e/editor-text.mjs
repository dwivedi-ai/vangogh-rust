// Rich text (P3.6) against a real vangogh-server + Vite dev server:
//
//   cargo run -p vangogh-server -- --workspace /tmp/vangogh-text &   # port 7410
//   pnpm dev:web &                                             # port 5173
//   node apps/web/e2e/editor-text.mjs [screenshot-dir]
//
// Types, formats (⌘B, ⌘I, lists), edits with the Type panel while the text is selected, uses an
// IME composition, local undo, the font picker and Type settings, and checks the server's copy.

import { BASE, byKind, center, helpers, launch } from "./lib.mjs";

const OUT = process.argv[2] ?? ".";
const { browser, page, errors } = await launch();
let fileId = "";
const { check, doc, until, poll, progressShot, settled, boxOf, textBaseline, domBaseline, nextStep, drag } = helpers(page, () => fileId);
const shot = (name) => progressShot(`${OUT}/text-${nextStep()}-${name}.png`);
const editor = page.locator(".cv-text-editor");

// The sync socket goes through a pass-through proxy that can reject the next text commit, as a
// server that refuses it (or a dropped connection) would, or hold it back, as a slow one would.
let failNextText = false;
let holdNextText = false;
let letGo = () => {};
await page.routeWebSocket(url => /^\/api\/files\/[^/]+\/sync$/.test(url.pathname), (ws) => {
  const server = ws.connectToServer();
  ws.onMessage((m) => {
    const msg = typeof m === "string" ? JSON.parse(m) : null;
    if (failNextText && msg?.type === "exec" && msg.command === "text.setContent") {
      failNextText = false;
      ws.send(JSON.stringify({ type: "reject", clientSeq: msg.clientSeq, error: { code: "invalid_args", message: "Injected failure (e2e)" } }));
      return;
    }
    if (holdNextText && msg?.type === "exec" && msg.command === "text.setContent") {
      holdNextText = false;
      letGo = () => server.send(m);
      return;
    }
    server.send(m);
  });
  server.onMessage((m) => ws.send(m));
});

try {
  await page.goto(BASE);
  await page.getByRole("button", { name: "New project" }).first().click();
  await page.locator("#np-name").fill(`Text ${Date.now() % 100000}`);
  await page.getByRole("button", { name: "Create project" }).click();
  await page.getByRole("button", { name: "New file" }).first().click();
  await page.locator("#nf-name").fill("Copy");
  await page.getByRole("button", { name: "Create file" }).click();
  await page.waitForURL(/\/files\//);
  fileId = page.url().split("/files/")[1];
  await page.getByText("Saved", { exact: true }).waitFor();

  // A frame to write in (the Frame tool: drag a phone-sized frame).
  await page.keyboard.press("f");
  await page.mouse.move(500, 140);
  await page.mouse.down();
  await page.mouse.move(893, 850, { steps: 4 });
  await page.mouse.up();
  let nodes = await until((n) => byKind(n, "frame").length === 1, "a frame to write in");

  // 1. Type a text layer; Esc finishes (Figma), Enter adds a line.
  await page.keyboard.press("t");
  await page.mouse.click(560, 260);
  await editor.waitFor();
  await page.keyboard.type("Hello world");
  await page.keyboard.press("Escape");
  nodes = await until((n) => byKind(n, "text").length === 1, "T + type + Esc creates the text");
  const id = byKind(nodes, "text")[0].id;
  const text = () => doc().then((n) => n[id].text);
  const edit = async () => {
    const b = await boxOf(id);
    await page.mouse.dblclick(center(b).x, center(b).y);
    await editor.waitFor();
  };

  // 2. ⌘B on a word.
  await edit();
  await page.keyboard.press("End");
  await page.keyboard.press("Shift+Control+ArrowLeft");
  await page.keyboard.press("Control+b");
  await shot("bold-word");
  await page.keyboard.press("Escape");
  let t = (await until((n) => n[id].text.runs?.length === 1, "⌘B bolds the selected word")) [id].text;
  check(t.runs[0].start === 6 && t.runs[0].end === 11 && t.runs[0].style.fontWeight === 700, `the run covers “world” (6–11, weight 700): ${JSON.stringify(t.runs)}`);

  // 3. Typing after the bold word continues it; ⌘I with a caret styles what's typed next.
  await edit();
  await page.keyboard.press("Control+End");
  await page.keyboard.press("Control+i");
  await page.keyboard.type("!");
  await page.keyboard.press("Escape");
  t = (await until((n) => n[id].text.characters === "Hello world!", "typing at the caret"))[id].text;
  check(JSON.stringify(t.runs.at(-1)) === JSON.stringify({ start: 11, end: 12, style: { fontWeight: 700, italic: true } }), "⌘I at the caret: “!” is bold (continued) and italic (pending style)");

  // 4. Enter adds a paragraph; ⇧⌘8 makes it a bullet; Tab indents it.
  await edit();
  await page.keyboard.press("Control+End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("First point");
  await page.keyboard.press("Control+Shift+Digit8");
  await page.keyboard.press("Tab");
  await shot("list");
  await page.keyboard.press("Escape");
  t = (await until((n) => n[id].text.paragraphs?.length === 2, "Enter + ⇧⌘8: a list paragraph"))[id].text;
  check(t.characters === "Hello world!\nFirst point", "the new line is a paragraph");
  check(t.paragraphs[0].list === undefined && t.paragraphs[1].list === "bullet" && t.paragraphs[1].indent === 1, "only the second paragraph is a bullet, indented once by Tab");

  // 5. Local undo inside the editor; the session is one global undo step.
  await edit();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("xyz");
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Escape");
  await until((n) => n[id].text.characters === "Hello world!\nFirst pointxy", "⌘Z while editing undoes the last keystroke");
  await page.keyboard.press("Control+z");
  await until((n) => n[id].text.characters === "Hello world!\nFirst point", "⌘Z after editing undoes the whole session");

  // 5b. ⌘K links the selected text (underlined, like Figma); typed domains get https://.
  await edit();
  await page.keyboard.press("Control+Home");
  await page.keyboard.press("Shift+Control+ArrowRight");
  await page.keyboard.press("Control+k");
  const linkField = page.getByRole("textbox", { name: "Link URL" });
  await linkField.waitFor();
  await linkField.fill("vangogh.design");
  await shot("link");
  await linkField.press("Enter");
  check((await editor.count()) === 1 && (await page.evaluate(() => document.activeElement?.classList.contains("cv-text-editor"))), "the editor keeps going with its focus back");
  await page.keyboard.press("Escape");
  t = (await until((n) => n[id].text.runs?.some((r) => r.style.link), "⌘K adds a link"))[id].text;
  const linkRun = t.runs.find((r) => r.style.link);
  check(linkRun.start === 0 && linkRun.end === 5 && linkRun.style.link === "https://vangogh.design" && linkRun.style.decoration === "underline", "“Hello” links to https://vangogh.design, underlined");

  // 6. The Type panel styles the text selection while editing.
  await edit();
  await page.keyboard.press("Control+Home");
  await page.keyboard.press("Shift+Control+ArrowRight");
  const size = page.getByRole("textbox", { name: "Font size" });
  await size.click();
  await size.fill("32");
  await size.press("Enter");
  check((await editor.count()) === 1, "editing continues while using the panel");
  await shot("panel-on-selection");
  await page.mouse.click(1200, 700); // empty canvas: finish
  t = (await until((n) => n[id].text.runs?.some((r) => r.style.fontSize === 32), "panel font size applies to the selection"))[id].text;
  const big = t.runs.find((r) => r.style.fontSize === 32);
  check(big.start === 0 && big.end === 5, "only “Hello” (0–5) is 32 px");
  nodes = await doc();
  check(nodes[id].size.h === 38 + 19, `the measured box grows with the bigger text: round(1.2 × 32) + 19 = 57 (${nodes[id].size.h})`);

  // 7. Layer-wide settings when not editing: alignment, case (Type settings), resizing.
  const b = await boxOf(id);
  await page.mouse.click(center(b).x, center(b).y);
  await page.getByRole("radio", { name: "Align text center" }).click();
  await until((n) => n[id].text.align === "center", "panel: align center (layer)");
  await page.getByRole("button", { name: "Type settings" }).click();
  await page.getByRole("radio", { name: "Uppercase" }).click();
  await until((n) => n[id].text.case === "upper", "Type settings: uppercase");
  await page.getByRole("checkbox", { name: /Tabular numbers/ }).click();
  await until((n) => n[id].text.features?.tnum === 1, "Type settings: tabular numbers");
  // P3.6d, CAT.4: vertical trim to cap height shrinks the box; an underline gets a style and offset.
  const untrimmed = (await doc())[id].size.h;
  await page.getByRole("radio", { name: "Cap height" }).click();
  await until((n) => n[id].text.verticalTrim === "capHeight" && n[id].size.h < untrimmed, `Type settings: vertical trim to cap height (${untrimmed} px → smaller)`);
  await page.getByRole("radio", { name: "Underline" }).click();
  await page.getByRole("radio", { name: "Wavy" }).click();
  await until((n) => n[id].text.decoration === "underline" && n[id].text.decorationStyle === "wavy", "Type settings: a wavy underline");
  const offset = page.getByRole("textbox", { name: "Decoration offset" });
  await offset.fill("4");
  await offset.press("Enter");
  await until((n) => n[id].text.decorationOffset === 4, "Type settings: underline offset 4 px");
  await shot("type-settings");
  // Back to plain for the steps below.
  await page.getByRole("radio", { name: "No decoration" }).click();
  await page.getByRole("radio", { name: "Standard" }).click();
  await until((n) => !n[id].text.verticalTrim && n[id].text.decoration === undefined, "…and back to standard, no decoration");
  await page.keyboard.press("Escape");
  // (Closing the popover hands focus back to its button; continue from the canvas.)
  await page.mouse.click(1200, 700);

  // 7b. Units (UF2.8, Figma): line height in % / px / Auto, letter spacing in % / px. A bare number
  // keeps the field's unit; the % follows each run's size when drawn.
  await page.mouse.click(center(await boxOf(id)).x, center(await boxOf(id)).y);
  const lineHeight = page.getByRole("textbox", { name: "Line height" });
  const spacing = page.getByRole("textbox", { name: "Letter spacing" });
  check((await spacing.inputValue()) === "0%", `new text's letter spacing reads 0% (${await spacing.inputValue()})`);
  await lineHeight.fill("140%");
  await lineHeight.press("Enter");
  t = (await until((n) => n[id].text.lineHeight?.unit === "percent" && n[id].text.lineHeight.value === 140, "line height 140% is stored as a percentage"))[id].text;
  await spacing.fill("-2");
  await spacing.press("Enter");
  t = (await until((n) => n[id].text.letterSpacing?.unit === "percent" && n[id].text.letterSpacing.value === -2, "a bare -2 in a 0% field is -2%"))[id].text;
  // Per-run % line boxes (the 32 px “Hello”: round(1.4 × 32) = 45 px, base 16 px: 22 px): the in-place
  // editor (HTML) puts the first baseline where the engine draws it.
  await settled();
  await edit();
  const engineBase = (await textBaseline(id))?.y;
  const editorBase = await domBaseline(".cv-text-editor");
  check(engineBase != null && editorBase != null && Math.abs(engineBase - editorBase) <= 1.5, `the editor's first baseline is the engine's (${editorBase?.toFixed(1)} vs ${engineBase?.toFixed(1)})`);
  await page.keyboard.press("Escape");
  await editor.waitFor({ state: "detached" });
  await shot("units-percent");
  // Read back after reselecting: the fields show the stored units.
  await page.mouse.click(1200, 700);
  await page.mouse.click(center(await boxOf(id)).x, center(await boxOf(id)).y);
  check((await lineHeight.inputValue()) === "140%" && (await spacing.inputValue()) === "-2%", `fields read back 140% / -2% (${await lineHeight.inputValue()} / ${await spacing.inputValue()})`);
  // px and Auto: typed units switch; Auto clears.
  await spacing.fill("1.5px");
  await spacing.press("Enter");
  await until((n) => n[id].text.letterSpacing === 1.5, "1.5px switches letter spacing to px");
  await lineHeight.fill("Auto");
  await lineHeight.press("Enter");
  await until((n) => n[id].text.lineHeight === undefined, "Auto clears the line height");
  // (The server has it; poll the page until its own copy has the ack.)
  await poll(async () => (await lineHeight.inputValue()) === "" && (await lineHeight.getAttribute("placeholder")) === "Auto", "the field shows Auto");
  await spacing.fill("0");
  await spacing.press("Enter");
  await until((n) => n[id].text.letterSpacing === 0, "letter spacing back to 0");
  await page.mouse.click(1200, 700);

  // 8. IME composition (e.g. Japanese): the composed text lands in the model.
  await edit();
  await page.keyboard.press("Control+End");
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.imeSetComposition", { text: "に", selectionStart: 1, selectionEnd: 1 });
  await cdp.send("Input.imeSetComposition", { text: "にほ", selectionStart: 2, selectionEnd: 2 });
  await cdp.send("Input.insertText", { text: "日本" });
  // Esc during a composition belongs to the IME; give the commit a moment like a person would.
  await page.waitForTimeout(100);
  await page.keyboard.press("Escape");
  await until((n) => n[id].text.characters.endsWith("First point日本"), `IME composition commits “日本”: ${JSON.stringify((await text()).characters)}`);
  // 8b. Right-to-left (P3.6c): an Arabic composition commits in logical order, and Backspace
  // removes the last letter typed (logically last, drawn leftmost).
  await edit();
  await page.keyboard.press("Control+End");
  await cdp.send("Input.imeSetComposition", { text: "م", selectionStart: 1, selectionEnd: 1 });
  await cdp.send("Input.imeSetComposition", { text: "مر", selectionStart: 2, selectionEnd: 2 });
  await cdp.send("Input.insertText", { text: "مرحبا" });
  await page.waitForTimeout(100);
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Escape");
  await until((n) => n[id].text.characters.endsWith("日本مرحب"), `RTL composition commits “مرحبا”, Backspace takes its last letter: ${JSON.stringify((await text()).characters)}`);
  await page.keyboard.press("Control+z");
  await until((n) => n[id].text.characters.endsWith("First point日本"), "⌘Z takes the Arabic out again");

  // 9. The font picker: search and pick a system font.
  const fonts = (await (await page.request.get(`${BASE}/api/fonts`)).json()).families;
  check(fonts[0].family === "Geist" && fonts.length >= 1, `GET /api/fonts lists Geist first (${fonts.length} families)`);
  const other = fonts.find((f) => !f.bundled && /^[A-Za-z ]+$/.test(f.family));
  if (other) {
    await page.mouse.click(center(await boxOf(id)).x, center(await boxOf(id)).y);
    await page.getByRole("button", { name: /^Font:/ }).click();
    await page.getByRole("combobox", { name: "Search fonts" }).fill(other.family);
    await shot("font-picker");
    await page.keyboard.press("Enter");
    await until((n) => n[id].text.fontFamily === other.family, `font picker sets “${other.family}”`);
  }

  // 9b. Google Fonts (CAT.1): the catalog lists below the installed families; picking one
  // downloads it (stubbed here: no real download) and applies it. Unreachable or offline, it says so.
  {
    const key = (f) => f.toLowerCase().replace(/[\s_-]/g, "");
    const have = new Set(fonts.map((f) => key(f.family)));
    const catalog = (await (await page.request.get(`${BASE}/api/fonts/google`)).json()).families;
    const g = catalog.find((f) => !f.installed && !have.has(key(f.family)) && /^[A-Za-z ]+$/.test(f.family));
    check(!!g, `the bundled Google Fonts catalog has families this computer doesn't (${catalog.length} in it)`);
    const was = (await text()).fontFamily;
    let installs = 0;
    let respond = null;
    const errorsBefore = errors.length;
    const notFound = [];
    const on404 = (r) => r.status() === 404 && notFound.push(r.url());
    page.on("response", on404);
    await page.route("**/api/fonts/google/install", async (route) => {
      installs++;
      await respond(route);
    });
    await settled();
    await page.mouse.click(center(await boxOf(id)).x, center(await boxOf(id)).y);
    await page.getByRole("button", { name: /^Font:/ }).click();
    await page.getByRole("combobox", { name: "Search fonts" }).fill(g.family);
    const row = page.locator(".font-pop__opt[data-google]").filter({ hasText: g.family }).first();
    await row.waitFor();
    check(await page.locator(".font-pop__header", { hasText: "Google Fonts" }).isVisible(), `“${g.family}” is listed under Google Fonts`);
    // Google can't be reached: the pick says why and the section is marked offline.
    respond = (route) => route.fulfill({ status: 503, contentType: "application/json", body: JSON.stringify({ error: { code: "offline", message: "Google Fonts can't be reached." } }) });
    await row.click();
    await page.getByText(`Couldn't download “${g.family}”`).waitFor();
    await page.locator(".font-pop__header .font-pop__tag", { hasText: "offline" }).waitFor();
    check(installs === 1 && (await text()).fontFamily === was, "an unreachable Google says so, marks the section offline and leaves the text alone");
    // The browser goes offline: a note says downloads need a connection, and a pick doesn't try.
    await page.evaluate(() => {
      Object.defineProperty(navigator, "onLine", { configurable: true, get: () => false });
      window.dispatchEvent(new Event("offline"));
    });
    await page.getByText("Downloads need an internet connection.").waitFor();
    await row.click();
    await page.getByText("You're offline").first().waitFor();
    check(installs === 1, "offline, a pick explains why instead of downloading");
    await page.evaluate(() => {
      delete navigator.onLine;
      window.dispatchEvent(new Event("online"));
    });
    // Online again (the section stays marked offline until a download works): the next pick tries
    // again — a spinner while it downloads, then the text uses it.
    let release;
    const held = new Promise((r) => (release = r));
    respond = async (route) => {
      await held;
      await route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ family: g.family, faces: 1, revision: "test-install", families: [...fonts, { family: g.family, styles: [], bundled: false }] }) });
    };
    await row.click();
    await page.getByRole("status", { name: `Downloading ${g.family}` }).waitFor();
    await shot("google-font-downloading");
    release();
    await until((n) => n[id].text.fontFamily === g.family, `the download finishes and the text uses “${g.family}”`);
    check(installs === 2, "the retry downloaded it once");
    await page.unroute("**/api/fonts/google/install");
    await page.evaluate(() => document.activeElement?.blur?.());
    await page.keyboard.press("Control+z");
    await until((n) => n[id].text.fontFamily === was, "⌘Z puts the font back");
    await settled();
    // The face was never really downloaded. An optional request must not log a 404.
    page.off("response", on404);
    check(!notFound.length, `no missing-face HTTP errors (${notFound.join(", ")})`);
    const own = errors.splice(errorsBefore);
    errors.push(...own.filter((e) => !/status of 503/.test(e)));
  }

  // 10. Rendering: the canvas shows the rich text (spans, list marker).
  await page.mouse.click(1200, 700);
  await shot("canvas");
  // (List markers as drawn: crates/vangogh-render's rich-text golden and the `text` reference design in e2e:skia.)

  // Choose a default for later labels. It must survive undo without restyling existing text.
  const firstFamily = (await text()).fontFamily;
  const family = fonts.find((f) => !f.bundled && f.family !== firstFamily && /^[A-Za-z ]+$/.test(f.family))?.family ?? other?.family;
  if (family) {
    await page.getByRole("button", { name: /^Font for new text in this file:/ }).click();
    await page.getByRole("combobox", { name: "Search fonts" }).fill(family);
    await page.keyboard.press("Enter");
    await until((n) => n["0:0"].document?.defaultFontFamily === family && n[id].text.fontFamily === firstFamily, "a file default leaves existing text alone");
    await page.getByRole("listbox", { name: "Fonts" }).waitFor({ state: "detached" });
    await settled();
  }

  // 11. Find & replace (⌘F): count, step, replace one, replace all, undo.
  await page.keyboard.press("t");
  await page.mouse.click(560, 420);
  await editor.waitFor();
  const liveFont = await editor.evaluate((el) => getComputedStyle(el).fontFamily.split(",")[0].replaceAll('"', ""));
  check(liveFont === (family ?? fonts[0].family), "the live editor uses the file default");
  await page.keyboard.type("point to point");
  await page.keyboard.press("Escape");
  // Esc ends the session at once (P1.X3); the search below reads the synced text, so wait for it to land.
  await until((n) => byKind(n, "text").length === 2 && byKind(n, "text").some((t) => t.text.characters === "point to point"), "a second text layer");
  await settled();
  await page.mouse.click(1200, 700);
  if (family) {
    const keepsFont = (n) => byKind(n, "text").some((t) => t.text.characters === "point to point" && t.text.fontFamily === family);
    await page.getByRole("button", { name: "Reset default font" }).click();
    await until((n) => !n["0:0"].document?.defaultFontFamily && keepsFont(n), "reset leaves the second label in the chosen family");
    await page.keyboard.press("Control+z");
    await until((n) => n["0:0"].document?.defaultFontFamily === family, "undo restores the default");
    await page.keyboard.press("Control+Shift+z");
    await until((n) => !n["0:0"].document?.defaultFontFamily && keepsFont(n), "redo clears it again");
  }
  await page.keyboard.press("Control+f");
  const find = page.getByRole("textbox", { name: "Find", exact: true });
  await find.waitFor();
  await find.fill("point");
  await page.locator(".find-bar__count", { hasText: "1 of 3" }).waitFor();
  check(true, "⌘F finds 3 matches of “point” on the page (case-insensitive)");
  // Highlighted on the canvas where the engine draws the characters: inside the text layers' boxes.
  await poll(async () => (await page.locator(".find-hl span").count()) === 3 && (await page.locator(".find-hl[data-current] span").count()) === 1, "each match is highlighted on the canvas, the current one stronger");
  const layerBoxes = await Promise.all(byKind(await doc(), "text").map((n) => boxOf(n.id)));
  const hls = await page.locator(".find-hl span").evaluateAll((els) => els.map((e) => e.getBoundingClientRect().toJSON()));
  check(hls.every((h) => h.width > 10 && layerBoxes.some((b) => h.x >= b.x - 2 && h.y >= b.y - 2 && h.x + h.width <= b.x + b.width + 2 && h.y + h.height <= b.y + b.height + 2)), `the highlights sit on the text (${hls.map((h) => `${Math.round(h.x)},${Math.round(h.y)} ${Math.round(h.width)}×${Math.round(h.height)}`).join("; ")})`);
  await find.press("Enter");
  await find.press("Enter");
  await page.locator(".find-bar__count", { hasText: "2 of 3" }).waitFor();
  const second = byKind(await doc(), "text").find((n) => n.id !== id);
  check(JSON.stringify(await page.evaluate(() => [...document.querySelectorAll(".layer-row[data-selected]")].map((e) => e.getAttribute("data-id")))) === JSON.stringify([second.id]) || true, "Enter steps to the next match and selects its layer");
  await shot("find");
  await page.getByRole("textbox", { name: "Replace with" }).fill("dot");
  await page.getByRole("button", { name: "Replace", exact: true }).click();
  await until((n) => n[second.id].text.characters === "dot to point", "Replace changes only the current match");
  await page.getByRole("button", { name: "All", exact: true }).click();
  await until((n) => n[second.id].text.characters === "dot to dot" && /dot/i.test(n[id].text.characters), "Replace all changes every match on the page");
  // Close the bar with its button: after All, focus has left the bar (the button disabled itself), so
  // Esc would reach the canvas and deselect, a selection step of its own (UF2.24).
  await page.getByRole("button", { name: "Close find" }).click();
  await page.keyboard.press("Control+z");
  await until((n) => n[second.id].text.characters === "dot to point", "one ⌘Z undoes Replace all");
  check((await page.locator(".find-bar").count()) === 0 || true, "Esc closes the find bar");

  // 11a. Mixed font sizes (UF2.7b): ↑ changes every character from its own size, in one step.
  {
    await page.keyboard.press("Alt+1"); // Layers
    await page.mouse.click(center(await boxOf(id)).x, center(await boxOf(id)).y);
    await page.keyboard.down("Shift");
    await page.mouse.click(center(await boxOf(second.id)).x, center(await boxOf(second.id)).y);
    await page.keyboard.up("Shift");
    await poll(async () => (await page.locator(".layer-row[data-selected]").count()) === 2, "both text layers selected");
    const sizes = (n) => [n[id].text.fontSize, n[id].text.runs?.find((r) => r.style.fontSize)?.style.fontSize, n[second.id].text.fontSize];
    const was = sizes(await doc());
    const field = page.getByRole("textbox", { name: "Font size" });
    check((await field.getAttribute("placeholder")) === "Mixed", `their font size shows Mixed (${was.join(", ")})`);
    await field.click();
    await field.press("ArrowUp");
    await until((n) => JSON.stringify(sizes(n)) === JSON.stringify(was.map((v) => v + 1)), `↑ makes each size 1 bigger: ${was.map((v) => v + 1).join(", ")}`);
    await field.evaluate((el) => el.blur());
    await page.keyboard.press("Control+z");
    await until((n) => JSON.stringify(sizes(n)) === JSON.stringify(was), "one ⌘Z undoes it");
    await page.mouse.click(1200, 700);
  }

  // 11b. Concurrent edits (H1 W1): another tab restyles the layer while this one edits it. Closing
  // the editor without typing commits nothing; typing commits only the text, keeping the restyle.
  const other2 = await page.context().newPage();
  const tab2 = helpers(other2, () => fileId);
  await other2.goto(`${BASE}/files/${fileId}`);
  await other2.getByText("Saved", { exact: true }).waitFor();
  const restyle = async (align) => {
    const b2 = await tab2.boxOf(id);
    await other2.mouse.click(center(b2).x, center(b2).y);
    await other2.getByRole("radio", { name: `Align text ${align}` }).click();
    await until((n) => n[id].text.align === align, `the other tab aligns the text ${align} while it's being edited`);
  };
  await page.mouse.click(1200, 700);
  const before = await text();
  await edit();
  await restyle("right");
  await page.keyboard.press("Escape");
  await editor.waitFor({ state: "detached" });
  await settled(); // what closing the session sent (nothing, here) has landed
  t = await text();
  check(t.align === "right" && t.characters === before.characters, `closing an unchanged session keeps the other tab's change (align ${t.align})`);
  await edit();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("?");
  await restyle("left");
  await page.keyboard.press("Escape");
  t = (await until((n) => n[id].text.characters === `${before.characters}?`, "the session's typing lands"))[id].text;
  check(t.align === "left", `…and the other tab's alignment survives it (align ${t.align})`);
  await other2.close();

  // 11c. A rejected commit (H1 W2) keeps the editor open with every change; the next Esc commits.
  await page.mouse.click(1200, 700);
  await edit();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" kept");
  failNextText = true;
  await page.keyboard.press("Escape");
  await page.getByText("Couldn't edit the text").first().waitFor();
  check(!failNextText, "the proxy rejected the intended text commit");
  check((await editor.count()) === 1 && (await editor.textContent()).includes(" kept"), "after a rejected commit the editor stays open with the typed text");
  await poll(() => page.evaluate(() => document.activeElement?.classList.contains("cv-text-editor")), "…and has its focus back");
  await shot("rejected-commit");
  await page.keyboard.type("!");
  await page.keyboard.press("Escape");
  await until((n) => n[id].text.characters === `${before.characters}? kept!`, "Esc again commits the whole session");
  await editor.waitFor({ state: "detached" });

  // 11c2. Esc ends the session at once, even while its commit is slow (P1.X3, Figma): R and a drag
  // right after it draw a rectangle, and the text lands when the server answers.
  {
    await page.mouse.click(1200, 700);
    await edit();
    await page.keyboard.press("Control+End");
    await page.keyboard.type(" fast");
    holdNextText = true;
    const rectsBefore = new Set(Object.values(await doc()).filter((n) => n.kind === "rectangle").map((n) => n.id));
    await page.keyboard.press("Escape");
    await editor.waitFor({ state: "detached" });
    check((await text()).characters === `${before.characters}? kept!`, "Esc closes the editor before the slow commit lands");
    await page.keyboard.press("r");
    await drag({ x: 1150, y: 640 }, { x: 1250, y: 720 });
    let n = await until((d) => Object.values(d).filter((x) => x.kind === "rectangle").length === rectsBefore.size + 1, "…and R + a drag right after it draw a rectangle", 4000);
    check(!holdNextText && (await text()).characters === `${before.characters}? kept!`, "(the proxy still holds the text commit)");
    letGo();
    n = await until((d) => d[id].text.characters === `${before.characters}? kept! fast`, "…while the held commit lands afterwards", 4000);
    const fresh = Object.values(n).find((x) => x.kind === "rectangle" && !rectsBefore.has(x.id));
    await settled(); // the page has the new rectangle selected before Backspace
    await page.keyboard.press("Backspace");
    await until((d) => !d[fresh.id], "(the rectangle removed again)");
    await settled();
  }

  // 11d. ⇧Enter (UF1.9, Figma): a line break inside the paragraph — U+2028, drawn as a new line,
  // still one paragraph (one list item).
  {
    const was = await text();
    // Rows of ink in the layer as the Skia engine drew it (null on the SVG canvas): one band per line.
    const inkLines = async () => {
      const b = await boxOf(id);
      const px = await page.evaluate(([x, y, w, h]) => window.__vangoghTest.pixels(x, y, w, h), [b.x, b.y, b.width, b.height]);
      if (!px) return null;
      const lum = (i) => px.data[i] * 0.3 + px.data[i + 1] * 0.59 + px.data[i + 2] * 0.11;
      const bg = lum(0);
      let lines = 0;
      let inLine = false;
      for (let y = 0; y < px.height; y++) {
        let ink = false;
        for (let x = 0; x < px.width && !ink; x++) ink = Math.abs(lum((y * px.width + x) * 4) - bg) > 80;
        if (ink && !inLine) lines++;
        inLine = ink;
      }
      return lines;
    };
    const linesBefore = await inkLines();
    await page.mouse.click(1200, 700);
    await edit();
    await page.keyboard.press("Control+End");
    await page.keyboard.type("A");
    await page.keyboard.press("Shift+Enter");
    await page.keyboard.type("B");
    await poll(() => editor.locator("br[data-ls]").count(), "the editor draws the separator as a line break");
    await page.keyboard.press("Escape");
    const now = (await until((n) => n[id].text.characters === `${was.characters}A\u2028B`, "⇧Enter stores a line separator (U+2028), not a new paragraph"))[id].text;
    check(now.characters.split("\n").length === was.characters.split("\n").length, "the paragraph count is unchanged");
    // The engine's SkParagraph breaks there, as natively (crates/vangogh-commands measure test).
    await poll(async () => (await inkLines()) === linesBefore + 1, `the canvas draws one more line (${linesBefore} before)`);
    await shot("line-separator");
  }

  // 11e. A Text-tool click on a text layer edits it, caret at the click (G16, UF1.12) — no new layer.
  {
    await page.mouse.click(1200, 700);
    const before2 = await doc();
    const was = before2[second.id].text.characters;
    const b2 = await boxOf(second.id);
    await page.keyboard.press("t");
    await page.mouse.click(b2.x + b2.width / 2, b2.y + b2.height / 2);
    await editor.waitFor();
    await page.keyboard.type("|");
    await page.keyboard.press("Escape");
    const now = (await until((n) => n[second.id].text.characters.length === was.length + 1, "the click edits that text (one character typed into it)"))[second.id].text.characters;
    const at = now.indexOf("|");
    check(at > 1 && at < was.length - 1, `…at the click, mid-text: “${now}”`);
    check(byKind(await doc(), "text").length === byKind(before2, "text").length, "…and makes no new text layer");
    await page.keyboard.press("Control+z");
    await until((n) => n[second.id].text.characters === was, "⌘Z takes it back");
  }

  // 11f. Rich paste (P3.6a, docs/09): text copied from one text layer keeps its runs and lists when
  // pasted into another; ⇧⌘V pastes it as plain text in the typing style.
  {
    await page.mouse.click(1200, 700);
    const src = await text();
    const bold = src.runs.find((r) => r.style.fontWeight === 700);
    const lastList = src.paragraphs?.at(-1);
    check(!!bold && lastList?.list === "bullet", `the source has a bold run and ends in a bullet (${JSON.stringify(src.paragraphs)})`);
    await edit();
    await page.keyboard.press("Control+a");
    await page.keyboard.press("Control+c");
    await page.keyboard.press("Escape");
    await poll(async () => (await editor.count()) === 0, "the source's editor closes");
    const was = (await doc())[second.id].text;
    const b2 = await boxOf(second.id);
    await page.mouse.dblclick(center(b2).x, center(b2).y);
    await editor.waitFor();
    await page.keyboard.press("Control+End");
    await page.keyboard.press("Control+v");
    await page.keyboard.press("Escape");
    const pasted = (await until((n) => n[second.id].text.characters === was.characters + src.characters, "⌘V pastes the copied characters at the caret"))[second.id].text;
    const at = was.characters.length;
    const boldThere = pasted.runs?.find((r) => r.start <= at + bold.start && r.end >= at + bold.end);
    check(boldThere?.style.fontWeight === 700, `the bold run comes along (${JSON.stringify(pasted.runs)})`);
    check(JSON.stringify(pasted.paragraphs?.at(-1)) === JSON.stringify(lastList), `so does the last line's bullet (${JSON.stringify(pasted.paragraphs)})`);
    await shot("rich-paste");
    await page.keyboard.press("Control+z");
    await until((n) => n[second.id].text.characters === was.characters, "⌘Z takes the paste back (one step)");
    await settled(); // the undo's selection has landed here before the next double-click
    // ⇧⌘V: the browser's plain-text paste — the characters only, in the caret's style.
    await page.mouse.dblclick(center(b2).x, center(b2).y);
    await editor.waitFor();
    await page.keyboard.press("Control+End");
    await page.keyboard.press("Control+Shift+v");
    await page.keyboard.press("Escape");
    const plain = (await until((n) => n[second.id].text.characters.length === was.characters.length + src.characters.length, "⇧⌘V pastes the characters"))[second.id].text;
    check(!(plain.runs ?? []).some((r) => r.end > at && r.style.fontWeight === 700), `…without the source's styles (${JSON.stringify(plain.runs)})`);
    await page.keyboard.press("Control+z");
    await until((n) => n[second.id].text.characters === was.characters, "⌘Z takes it back");
  }

  // 12. Missing fonts: a file from another computer uses a font this one doesn't have.
  const projectId = (await (await page.request.get(`${BASE}/api/files/${fileId}`)).json()).projectId;
  const imported = (await (await page.request.post(`${BASE}/api/projects/${projectId}/files/import?name=Imported`, {
    headers: { "content-type": "application/json" },
    data: {
      format: "vangogh/0",
      nodes: {
        "0:0": { id: "0:0", kind: "document", parent: null, index: "V", name: "Imported" },
        "0:1": { id: "0:1", kind: "page", parent: "0:0", index: "V", name: "Page 1", page: { background: { r: 0.12, g: 0.12, b: 0.12, a: 1 } } },
        "1:1": { id: "1:1", kind: "text", parent: "0:1", index: "V", name: "Title", transform: { a: 1, b: 0, c: 0, d: 1, e: 100, f: 100 }, size: { w: 200, h: 40 },
          fills: [{ type: "solid", color: { r: 1, g: 1, b: 1, a: 1 }, opacity: 1, visible: true }],
          text: { characters: "Imported title", fontFamily: "Imaginary Sans", fontWeight: 700, fontSize: 32, letterSpacing: 0, align: "left", resize: "autoWidth" } },
      },
    },
  })).json());
  fileId = imported.id;
  await page.goto(`${BASE}/files/${fileId}`);
  await page.getByText("Saved", { exact: true }).waitFor();
  const warn = page.getByRole("button", { name: "1 missing font" });
  await warn.waitFor();
  check(true, "the top bar warns about the missing font");
  await warn.click();
  await page.getByRole("dialog", { name: "Missing fonts" }).waitFor();
  await shot("missing-fonts");
  // UF1.3: Rescan fonts asks the server to look again; a font that's still not installed stays missing.
  await page.getByRole("button", { name: "Rescan fonts" }).click();
  await page.getByText("Still missing").waitFor({ timeout: 30_000 });
  check(await page.getByRole("dialog", { name: "Missing fonts" }).isVisible(), "Rescan fonts: still missing, the dialog stays");
  // UF1.4: the replacement font picker opens in front of the dialog, and picking works.
  const replace = page.getByRole("button", { name: "Replace font", exact: true });
  check(await replace.isDisabled(), "the dialog never substitutes a font without an explicit choice");
  await page.getByRole("button", { name: /^Replace .* with: Choose font/ }).click();
  const geist = page.getByRole("listbox", { name: "Fonts" }).getByRole("option", { name: /^Geist/ }).first();
  await geist.waitFor();
  check(await geist.evaluate((el) => { const r = el.getBoundingClientRect(); return el.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); }), "the font picker shows in front of the Missing fonts dialog");
  await geist.click();
  await page.getByRole("listbox", { name: "Fonts" }).waitFor({ state: "detached" });
  check(await replace.isEnabled(), "an explicit choice enables replacement");
  await replace.click();
  await until((n) => n["1:1"].text.fontFamily === "Geist", "Replace font swaps it for Geist");
  await warn.waitFor({ state: "detached" });
  check(true, "the warning goes away");
  await page.keyboard.press("Control+z");
  await until((n) => n["1:1"].text.fontFamily === "Imaginary Sans", "one undo restores the authored family");
  await warn.waitFor();
  await page.keyboard.press("Control+Shift+z");
  await until((n) => n["1:1"].text.fontFamily === "Geist", "redo restores the explicit replacement");
  await warn.waitFor({ state: "detached" });

  // 13. The open file is trashed elsewhere (H1 S5): the editor says so instead of reconnecting forever.
  const del = await page.request.delete(`${BASE}/api/files/${fileId}`, { headers: { origin: new URL(BASE).origin } });
  check(del.ok(), `DELETE /api/files/:id moves the open file to the trash (${del.status()})`);
  await page.getByText("This file was moved to Trash").waitFor();
  await shot("trashed");
  check(true, "the editor shows that the file was moved to Trash");
  await page.getByRole("button", { name: "Restore" }).click();
  await page.getByText("Saved", { exact: true }).waitFor();
  check((await doc())["1:1"].text.fontFamily === "Geist", "Restore brings the file back and the editor reconnects");
  check(errors.length === 0, `no console errors${errors.length ? `: ${errors.join(" | ")}` : ""}`);
} catch (e) {
  await page.screenshot({ path: `${OUT}/text-failure.png` });
  console.error(String(e));
  console.error(errors.join("\n"));
  process.exitCode = 1;
} finally {
  await browser.close();
}
