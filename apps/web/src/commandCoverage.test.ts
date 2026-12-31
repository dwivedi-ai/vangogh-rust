import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import registry from "../../../packages/engine/contracts/commands.json";

/*
 * Command coverage (TODO P1.10.1): every document change the app makes goes through a command
 * registered in Rust (`vangogh-commands`), so it is validated, undoable, attributed — and the AI can do
 * it too. This checks the app only names commands that exist, and that every registered command
 * is reachable from the UI unless it is listed below as AI/CLI-only on purpose or is a system command.
 */

/** Registered commands the UI deliberately doesn't call (each with the reason). */
const NOT_IN_UI: Record<string, string> = {
  "markup.apply": "the AI's bulk create/patch format (the UI edits layers one command at a time)",
  "node.organize":
    "the harness and CLI can regroup layers across multiple parents in one transaction. Editor drags use node.move for a single destination",
  "library.update":
    "Libraries ▸ Updates calls POST /api/files/:id/library/update, which runs it on the server with the published definitions (several libraries in one undo step)",
  "library.swap":
    "Libraries ▸ a library ▸ Swap library calls POST /api/files/:id/library/swap, which runs it on the server with the new library's published definitions",
  "library.import":
    "the UI copies library items in as part of the command that uses them (instance.create / instance.swap with `from`); importing alone is for the AI and the CLI",
  "node.setStackGaps":
    "the Check panel runs it from a spacing finding's fix (`fixesToApply` in editor/checks/designCheck.ts), so the command name arrives as data",
};

/**
 * Registered commands whose UI is still being built (each with the TODO that adds it). Unlike
 * NOT_IN_UI this list must shrink to empty: an entry that the UI now calls fails as stale.
 */
const PENDING_UI: Record<string, string> = {};

const SRC = join(__dirname);
const files: string[] = [];
(function walk(dir: string) {
  for (const f of readdirSync(dir)) {
    const p = join(dir, f);
    if (statSync(p).isDirectory()) walk(p);
    else if (/\.(ts|tsx)$/.test(f) && !/\.test\.tsx?$/.test(f) && f !== "mock.ts") files.push(p);
  }
})(SRC);

const NAME = String.raw`([a-z][a-zA-Z]*\.[a-zA-Z]+)`;
/** Command names the app dispatches: `command: "…"`, `exec("…"`, and the command tables. */
function dispatched(source: string): string[] {
  const out: string[] = [];
  for (const re of [new RegExp(String.raw`command:\s*"${NAME}"`, "g"), new RegExp(String.raw`\bexec\(\s*"${NAME}"`, "g")]) {
    for (const m of source.matchAll(re)) out.push(m[1]!);
  }
  // Lookup tables keyed or valued by command name (e.g. SHAPE_COMMAND, COMMAND_VERB).
  for (const table of source.matchAll(/const (?:SHAPE_COMMAND|COMMAND_VERB)\b[^{]*\{([\s\S]*?)\n\};/g)) {
    for (const m of table[1]!.matchAll(new RegExp(String.raw`"${NAME}"`, "g"))) out.push(m[1]!);
  }
  return out;
}

const registered = new Set(registry.map((c: { name: string }) => c.name));
/** Commands only vanGogh runs (e.g. `screen.addCaptured`, Lens adding screens): never offered by the app. */
const system = new Set(registry.filter((c: { system: boolean }) => c.system).map((c: { name: string }) => c.name));
const used = new Map<string, string[]>();
for (const f of files) {
  for (const name of dispatched(readFileSync(f, "utf8"))) used.set(name, [...(used.get(name) ?? []), f.slice(SRC.length + 1)]);
}

describe("command coverage", () => {
  it("finds the app's commands", () => {
    expect(used.size).toBeGreaterThan(30);
  });

  it("the app only dispatches registered commands", () => {
    const unknown = [...used.entries()].filter(([name]) => !registered.has(name)).map(([name, where]) => `${name} (in ${[...new Set(where)].join(", ")})`);
    expect(unknown).toEqual([]);
  });

  it("the app never dispatches a system command", () => {
    expect(system.size).toBeGreaterThan(0);
    expect([...system].filter((name) => used.has(name))).toEqual([]);
  });

  it("every registered command is in the UI or listed as AI/CLI-only", () => {
    const missing = [...registered].filter((name) => !system.has(name) && !used.has(name) && !(name in NOT_IN_UI) && !(name in PENDING_UI));
    expect(missing).toEqual([]);
    const stale = [...Object.keys(NOT_IN_UI), ...Object.keys(PENDING_UI)].filter((name) => !registered.has(name) || used.has(name));
    expect(stale).toEqual([]);
  });
});
