#!/usr/bin/env node
// Regenerate the bundled Google Fonts catalog (crates/vangogh-ai/assets/google-fonts.json, CAT.1)
// from fonts.google.com's public metadata: family, category, styles (weight + italic), variable
// axes, most popular first. The server lists it offline and downloads a family when it's picked.
//   node scripts/google-fonts-catalog.mjs
import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const OUT = join(dirname(fileURLToPath(import.meta.url)), "../crates/vangogh-ai/assets/google-fonts.json");
const res = await fetch("https://fonts.google.com/metadata/fonts");
if (!res.ok) throw new Error(`metadata: HTTP ${res.status}`);
const meta = await res.json();
const families = meta.familyMetadataList
  .filter((f) => f.fonts && Object.keys(f.fonts).length)
  .sort((a, b) => (a.popularity ?? 1e9) - (b.popularity ?? 1e9))
  .map((f) => ({
    family: f.family,
    category: (f.category ?? "").toLowerCase().replace(/\s+/g, "-"),
    // "400", "400i", …
    styles: Object.keys(f.fonts).sort(),
    ...(f.axes?.length ? { axes: f.axes.map((a) => ({ tag: a.tag, min: a.min, max: a.max, default: a.defaultValue })) } : {}),
  }));
writeFileSync(OUT, `${JSON.stringify({ source: "https://fonts.google.com/metadata/fonts", families })}\n`);
console.log(`${families.length} families → ${OUT}`);
