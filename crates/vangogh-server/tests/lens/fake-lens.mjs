#!/usr/bin/env node
// A stand-in for tools/vangogh-lens/lens.mjs in the server's tests (no Chrome): `capture --stream`
// answers with the fixture capture in ./capture (a real one of a tiny page) for every route and
// width. It first checks that the address it was given answers (so a test sees the dev or
// static server Lens started was really up).
// It "finds" the routes / and /about/ (or --routes). Files in the served folder (--dir) change it:
//   HANG       find the routes, then hang with a child process until killed (pids go to HANG)
//   FAILROUTES find the routes, fail every one, exit 1 (no screens)
//   NOSANDBOX  say the browser runs without Chrome's sandbox (as lens.mjs does when it can't have one)
//   FONT       the first screen comes with a web font ("Lens Server Test Face")
import { copyFileSync, existsSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { spawn } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const arg = (k) => {
  const i = argv.indexOf(`--${k}`);
  return i >= 0 ? argv[i + 1] : undefined;
};
const out = arg("out");
for (const d of ["captures", "blobs", "fonts"]) mkdirSync(join(out, d), { recursive: true });
writeFileSync(join(out, "args.json"), JSON.stringify(argv));
const emit = (e) => process.stdout.write(JSON.stringify(e) + "\n");

if (arg("url")) {
  const r = await fetch(arg("url"));
  if (r.status >= 500) {
    console.error(`the app answered ${r.status}`);
    process.exit(1);
  }
}
const marker = (name) => arg("dir") && existsSync(join(arg("dir"), name));
emit({ event: "browser", version: "147.0.7727.15", revision: "1217", sandbox: !marker("NOSANDBOX"), lastKnownGood: { version: "147.0.7727.15", revision: "1217" } });
const routes = arg("routes")?.split(",") ?? ["/", "/about/"];
emit({ event: "routes", routes });
const hang = arg("dir") && join(arg("dir"), "HANG");
if (marker("FAILROUTES")) {
  for (const route of routes) emit({ event: "routeFailed", route, error: "net::ERR_ABORTED" });
  process.exit(1);
} else if (hang && existsSync(hang)) {
  const child = spawn("sleep", ["300"], { stdio: "ignore" });
  writeFileSync(hang, JSON.stringify([process.pid, child.pid]));
  setInterval(() => {}, 1000);
} else {
  for (const b of readdirSync(join(here, "capture", "blobs"))) copyFileSync(join(here, "capture", "blobs", b), join(out, "blobs", b));
  const widths = (arg("widths") ?? "1440,768,390").split(",").map(Number);
  let fonts = [];
  if (marker("FONT")) {
    copyFileSync(join(here, "..", "..", "..", "..", "fixtures", "ds", "fonts", "GeistMono.ttf"), join(out, "fonts", "face.ttf"));
    fonts = [{ family: "Lens Server Test Face", weight: "400", style: "normal", file: "face.ttf" }];
  }
  for (const route of routes) {
    const slug = route.replace(/^\/|\/$/g, "").replace(/[^a-zA-Z0-9._-]+/g, "_") || "index";
    for (const w of widths) {
      const file = `captures/${slug}@${w}.json`;
      copyFileSync(join(here, "capture", "captures", w >= 1024 ? "index@1440.json" : "index@390.json"), join(out, file));
      emit({ event: "capture", route, width: w, file, fonts });
      fonts = [];
    }
  }
  emit({ event: "done", timings: {}, fonts: 0 });
}
