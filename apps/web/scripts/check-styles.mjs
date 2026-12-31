// Check source, including untracked feature styles. Design values belong in the
// theme. Geometry, authored document data and intrinsic ratios are separate.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { parseAst, transformWithOxc } from "vite";

const roots = ["src", "../../packages/ui/src"];
const files = roots.flatMap(root => readdirSync(root, { recursive: true })
  .filter(file => /\.(css|tsx)$/.test(file) && !/\.test\./.test(file))
  .map(file => join(root, file).replaceAll("\\", "/")));
const definitions = new Set();
const references = new Map();
const literal = /(?:#[\da-f]{3,8}\b|\b(?:rgba?|hsla?|oklch|oklab|lab|lch|cubic-bezier)\(|(?<![\w.-])(?:\d*\.)?\d+(?:px|r?em|ms|s|pt|vmin|vmax|[sld]?v[hw])\b)/i;
const numericRole = /\b(?:z-index|font-weight|line-height|opacity|letter-spacing)\s*:\s*(-?(?:\d+\.?\d*|\.\d+))(?=[\s;}])/g;
function issue(file, message) {
  console.error(file, message);
  process.exitCode = 1;
}
function referencesIn(file, text) {
  for (const [, name] of text.matchAll(/var\((--(?:ui|color|geist|space|text|size)-[\w-]+)/g)) {
    references.set(name, file);
  }
}
for (const file of files.filter(f => f.endsWith(".css"))) {
  const css = readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\/|url\("[^"]*"\)/g, "");
  for (const [, name] of css.matchAll(/(--[\w-]+)\s*:/g)) definitions.add(name);
  referencesIn(file, css);
  if (/packages\/ui\/src\/theme\/(fonts|design-system|tokens|scale)\.css$/.test(file)) continue;
  for (const line of css.split("\n")) {
    const value = line.replace(/--[\w-]+/g, "").match(literal)?.[0];
    if (value) issue(file, "Use a theme token for " + value + " in " + line.trim().slice(0, 90));
    for (const [match, number] of line.matchAll(numericRole)) {
      if (number === "0" || (match.startsWith("opacity") && number === "1")) continue;
      issue(file, "Use a theme role for " + match);
    }
  }
}

function visit(node, file) {
  if (!node || typeof node !== "object") return;
  if (node.type === "Property" && node.key.name === "style") {
    for (const property of node.value.properties ?? []) {
      const value = property.value?.value;
      if ((typeof value === "number" && value !== 0 && value !== 1) ||
          (typeof value === "string" && literal.test(value))) issue(file, "Tokenize inline " + property.key.name + " " + value);
    }
  }
  for (const child of Object.values(node)) visit(child, file);
}
for (const file of files.filter(f => f.endsWith(".tsx"))) {
  const source = readFileSync(file, "utf8");
  referencesIn(file, source.replace(/var\(--(?!ui-)/g, ""));
  for (const [match] of source.matchAll(/\b(?:size|sideOffset|collisionPadding|delayDuration|skipDelayDuration)=\{\d+\}/g)) {
    issue(file, "Use a size or overlay metric for " + match);
  }
  if (!source.includes("style=") || file.includes("/editor/canvas/")) continue;
  const { code } = await transformWithOxc(source, file);
  visit(parseAst(code).body, file);
}
// Layout aliases come from the typed metrics exposed by Vite.
const metrics = readFileSync("../../packages/ui/src/theme/metrics.ts", "utf8").split("} as const;")[0];
for (const [, key] of metrics.matchAll(/(\w+): \d+/g)) definitions.add("--ui-editor-" + key);
for (const [name, file] of references) if (!definitions.has(name)) issue(file, "Undefined theme token " + name);
console.log("Checked theme references and styling in", files.length, "files");
