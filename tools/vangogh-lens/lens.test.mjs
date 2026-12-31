// Unit tests for the Lens capture driver: `node --test tools/vangogh-lens/lens.test.mjs`.
import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { installedBrowsers, serveDir, slugOf } from "./lens.mjs";

test("every route gets its own capture file name", () => {
  const routes = ["/", "/index", "/about", "/about/team", "/about_team", "/关于", "/联系", "/über", "/ñ", "/a/b", "/a_b"];
  const slugs = routes.map(slugOf);
  assert.equal(new Set(slugs).size, routes.length, slugs.join(" "));
  // Plain routes keep their readable names.
  assert.equal(slugOf("/"), "index");
  assert.equal(slugOf("/about"), "about");
  assert.equal(slugOf("/a_b"), "a_b");
  assert.match(slugOf("/a/b"), /^a_b-[0-9a-f]{8}$/);
  for (const s of slugs) assert.match(s, /^[a-zA-Z0-9._-]+$/);
});

test("a malformed URL escape is a 400, and the static server keeps serving", async () => {
  const dir = mkdtempSync(join(tmpdir(), "lens-serve-"));
  writeFileSync(join(dir, "index.html"), "<!doctype html><p>ok</p>");
  const { url, close } = await serveDir(dir);
  try {
    assert.equal((await fetch(`${url}/100%`)).status, 400);
    assert.equal((await fetch(`${url}/%E0%A4%A`)).status, 400);
    assert.equal((await fetch(`${url}/`)).status, 200);
  } finally {
    close();
  }
});

test("installed Chrome, Chromium and Edge are candidates on every OS", () => {
  assert.ok(installedBrowsers("linux").includes("/usr/bin/google-chrome"));
  assert.ok(installedBrowsers("darwin").includes("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"));
  const win = installedBrowsers("win32", { PROGRAMFILES: "C:\\Program Files", LOCALAPPDATA: "C:\\Users\\u\\AppData\\Local" });
  assert.ok(win.some((p) => p.endsWith(join("Google", "Chrome", "Application", "chrome.exe"))));
  assert.ok(win.some((p) => p.endsWith(join("Microsoft", "Edge", "Application", "msedge.exe"))));
});

test("only a local https app's own certificate is accepted without checks", async () => {
  const { contextTls } = await import("./lens.mjs");
  assert.deepEqual(contextTls("https://localhost:5173/"), { ignoreHTTPSErrors: true });
  assert.deepEqual(contextTls("https://127.0.0.1:8443/app/"), { ignoreHTTPSErrors: true });
  assert.deepEqual(contextTls("https://[::1]:8443/"), { ignoreHTTPSErrors: true });
  assert.deepEqual(contextTls("https://example.com/"), {});
  assert.deepEqual(contextTls("http://localhost:3000/"), {});
});
