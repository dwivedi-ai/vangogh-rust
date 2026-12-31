import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { ALIGN_KEYS } from "./editor/doc/commands";
import { CHORDS, SHORTCUTS } from "./lib/shortcuts";
import { normalizeChord } from "./lib/keymap";
import { TOOLS } from "./toolbar/tools";

/*
 * Shortcut coverage (H1 X16): Settings ▸ Keyboard, the shortcuts panel and the menus list
 * `SHORTCUTS`; the editor binds its own map (`EditorPage.tsx` `useHotkeys({...})`). This ties the
 * two together, like `commandCoverage`: every chord the editor binds is listed (so it can be seen
 * and customized), and every customizable listed chord is bound somewhere.
 */

/** Chords bound but not listed on purpose (each with the reason). */
const UNLISTED: Record<string, string> = {
  Delete: "the same as Backspace (listed as Delete)",
  "Mod+Shift+=": "zoom in on keyboards where = needs Shift (listed as ⌘=)",
  "Mod+Shift+-": "zoom out, as ⌘− with Shift",
};

/** Listed, customizable chords bound outside EditorPage's map (each with where). */
const BOUND_ELSEWHERE: Record<string, string> = {
  ArrowLeft: "nudges: EditorPage's arrow-key effect (repeats while held)",
  ArrowRight: "nudges", ArrowUp: "nudges", ArrowDown: "nudges",
  "Shift+ArrowLeft": "big nudges", "Shift+ArrowRight": "big nudges", "Shift+ArrowUp": "big nudges", "Shift+ArrowDown": "big nudges",
  "Mod+K": "the command palette's own global binding (CommandPalette)",
  "Mod+C": "the clipboard: copy events (clipboard.ts)", "Mod+X": "the clipboard: cut events", "Mod+V": "the clipboard: paste events",
};

const source = readFileSync(join(__dirname, "editor/EditorPage.tsx"), "utf8");

/** The chords EditorPage's `useHotkeys({...})` binds, spreads included. */
function boundChords(): string[] {
  const start = source.indexOf("useHotkeys({");
  const end = source.indexOf("\n  });", start);
  const block = source.slice(start, end);
  const out: string[] = [];
  for (const m of block.matchAll(/^\s{4}(?:"([^"]+)"|\[CHORDS\.(\w+)\]|([A-Za-z]\w*)):/gm)) {
    if (m[1]) out.push(m[1].replace(/\\\\/g, "\\"));
    else if (m[2]) out.push(CHORDS[m[2] as keyof typeof CHORDS]);
    else if (m[3]) out.push(m[3]);
  }
  if (block.includes("...toolKeys")) for (const t of Object.values(TOOLS)) for (const sc of [t.shortcut, ...(t.aliases ?? [])]) if (sc) out.push(sc);
  if (block.includes("...alignKeys")) for (const k of Object.keys(ALIGN_KEYS)) out.push(`Alt+${k}`);
  return out;
}

describe("shortcut coverage (H1 X16)", () => {
  const listed = new Set(SHORTCUTS.map((s) => normalizeChord(s.keys)));
  const unlisted = new Set(Object.keys(UNLISTED).map(normalizeChord));
  const elsewhere = new Set(Object.keys(BOUND_ELSEWHERE).map(normalizeChord));
  const bound = boundChords().map(normalizeChord);

  it("finds the editor's bindings", () => {
    expect(bound.length).toBeGreaterThan(60);
    expect(bound).toContain(normalizeChord("Mod+/"));
  });

  it("lists every chord the editor binds (so it shows in Settings and can be customized)", () => {
    const missing = [...new Set(bound)].filter((c) => !listed.has(c) && !unlisted.has(c) && !/^\d$/.test(c));
    expect(missing).toEqual([]);
  });

  it("binds every customizable chord it lists", () => {
    const boundSet = new Set(bound);
    const unbound = SHORTCUTS.filter((s) => !s.fixed)
      .map((s) => normalizeChord(s.keys))
      .filter((c) => !boundSet.has(c) && !elsewhere.has(c) && !/^\d/.test(c));
    expect([...new Set(unbound)]).toEqual([]);
  });

  it("keeps its allow-lists honest", () => {
    // An UNLISTED chord that is now listed, or a BOUND_ELSEWHERE one EditorPage binds, is stale.
    expect([...unlisted].filter((c) => listed.has(c))).toEqual([]);
    expect([...elsewhere].filter((c) => bound.includes(c))).toEqual([]);
  });
});
