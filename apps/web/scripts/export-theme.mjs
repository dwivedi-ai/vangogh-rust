// pnpm --filter @vangogh/web theme:export [--check]
// Atelier's CSS export is resolved by the engine. Convert typography lengths once,
// preserve unitless mode values for CSS math and reject unexpected style syntax.
import { readFile, writeFile } from "node:fs/promises";
const file = "01M9P71DGT4DM6F31DHXXGEAQB";
const path = new URL("../../../packages/ui/src/theme/design-system.css", import.meta.url);
const response = await fetch(`http://127.0.0.1:7410/api/files/${file}/tokens/export?format=css`);
if (!response.ok) throw new Error(`Atelier export failed (${response.status})`);
const { text, warnings } = await response.json();
for (const warning of warnings) console.warn(warning);
for (const mode of ["dark", "dark-high-contrast", "light", "default", "compact"]) {
  if (!text.includes(`[data-theme~="${mode}"]`)) throw new Error("Missing theme " + mode);
}
for (const line of text.split("\n")) {
  if (!line || line === "}" || /^(?::root(?:, )?)?(?:\[data-theme~="[a-z-]+"\])? \{$/.test(line)) continue;
  if (!/^  --[a-z0-9-]+: (?:#[\da-f]{6,8}|-?[\d.]+(?:px)?|"Geist"|var\(--[a-z-]+\));$/i.test(line)) {
    throw new Error("Check new Atelier token syntax before importing " + line);
  }
}
const generated = "/* Atelier export. Regenerate with pnpm --filter @vangogh/web theme:export. */\n" +
  text.replace(/(-?[\d.]+)px;/g, (_, value) => value / 16 + "rem;");
if (process.argv.includes("--check")) {
  if (generated !== await readFile(path, "utf8")) throw new Error("Atelier has changed. Regenerate the theme.");
} else {
  await writeFile(path, generated);
}
