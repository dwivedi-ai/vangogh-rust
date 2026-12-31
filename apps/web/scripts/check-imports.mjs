// Walk static runtime imports using the same TypeScript transform as the web build.
import { readFileSync, readdirSync } from "node:fs";
import { posix, sep } from "node:path";
import { parseAst, transformWithOxc } from "vite";

const { dirname, join } = posix;
const files = new Set(
  readdirSync("src", { recursive: true })
    .map((path) => path.split(sep).join("/"))
    .filter((path) => /\.tsx?$/.test(path) && !/\.(test|d)\.tsx?$/.test(path)),
);
// Look only at runtime expressions. Comments can document routes and downloads can fetch
// arbitrary image URLs, but the server's endpoints and transport belong to the client.
function usesServer(node) {
  if (!node || typeof node !== "object") return false;
  if (node.type === "NewExpression" && node.callee.name === "WebSocket") return true;
  if (node.type === "MemberExpression" && node.property.name === "sendBeacon") return true;
  const value = node.type === "TemplateElement" ? node.value.cooked : node.value;
  if (typeof value === "string" && /^\/api(?:\/|$)/.test(value)) return true;
  return Object.values(node).some(usesServer);
}

const graph = new Map();
for (const path of files) {
  const { code } = await transformWithOxc(readFileSync(join("src", path), "utf8"), path, { verbatimModuleSyntax: true });
  const edges = [];
  const { body } = parseAst(code);
  if (!path.startsWith("api/") && /\/api|WebSocket|sendBeacon/.test(code) && usesServer(body)) {
    console.error("Move server access into src/api:", path);
    process.exitCode = 1;
  }
  for (const node of body) {
    const spec = node.source?.value;
    if (!spec?.startsWith(".")) continue;
    const base = join(dirname(path), spec).replace(/\.jsx?$/, "");
    const target = ["", ".ts", ".tsx", "/index.ts", "/index.tsx"].map((s) => base + s).find((p) => files.has(p));
    if (!target) continue;
    const sharedImportsView = /^(api|state|lib)\//.test(path) && /^(editor|pages|components)\//.test(target);
    const documentImportsView = path.startsWith("editor/doc/") && target.endsWith(".tsx");
    const featureImportsShell = path.startsWith("editor/") && path !== "editor/EditorPage.tsx" &&
      !path.startsWith("editor/shell/") && (target.startsWith("editor/shell/") || target === "editor/EditorPage.tsx");
    if (sharedImportsView || documentImportsView || featureImportsShell) {
      console.error("Invalid UI dependency", path, "->", target);
      process.exitCode = 1;
    }
    edges.push(target);
  }
  graph.set(path, edges);
}
const done = new Set(), stack = [];
function visit(path) {
  if (done.has(path)) return;
  if (stack.includes(path)) {
    console.error("Runtime cycle", [...stack.slice(stack.indexOf(path)), path].join(" -> "));
    process.exitCode = 1;
    return;
  }
  stack.push(path);
  for (const target of graph.get(path)) visit(target);
  stack.pop();
  done.add(path);
}
for (const path of files) visit(path);
console.log("Checked", files.size, "web modules");
