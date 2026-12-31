import type { FontFile, FontUse, NodeId } from "@vangogh/engine";
import { api } from "../../../api";
import { fetchFontFile } from "../../../api/fonts";
import type { SceneDoc } from "../../doc/geometry";

/** The faces the visible text under `root` uses (each layer's and each run's), without repeats. */
export function textFaces(doc: SceneDoc, root: NodeId): FontUse[] {
  const out = new Map<string, FontUse>();
  const add = (f: FontUse) => out.set(JSON.stringify([f.family, f.weight, f.italic]), f);
  const walk = (id: NodeId) => {
    const n = doc.get(id);
    if (!n || n.visible === false) return;
    const t = n.text;
    if (t) {
      const base = { family: t.fontFamily, weight: t.fontWeight, italic: t.italic ?? false };
      const len = t.characters.length;
      const covered = t.runs?.reduce((sum, r) => sum + Math.max(0, Math.min(r.end, len) - Math.max(r.start, 0)), 0) ?? 0;
      if (covered < len || !len) add(base);
      for (const r of t.runs ?? []) {
        add({ family: r.style.fontFamily ?? base.family, weight: r.style.fontWeight ?? base.weight, italic: r.style.italic ?? base.italic });
      }
    }
    for (const c of doc.children(id)) walk(c);
  };
  walk(root);
  return [...out.values()];
}

function base64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

const FORMATS: Record<string, [mime: string, format: string]> = {
  ttf: ["font/ttf", "truetype"],
  otf: ["font/otf", "opentype"],
  woff2: ["font/woff2", "woff2"],
  woff: ["font/woff", "woff"],
};

/** As the code download says it (vangogh-codegen `FontFile::kerning_note`). */
const kerningNote = (f: FontFile) =>
  `Chrome sets ${f.family} without kerning from this file: its kerning table holds ${f.oversizedKerning} pairs in one part, more than the 10922 a part can hold, and Chrome drops it. The canvas kerns it.`;

const cssString = (s: string) => `"${s.replace(/[\\"]/g, (c) => `\\${c}`).replace(/\n/g, "\\a ")}"`;
const xmlComment = (s: string) => s.replace(/--/g, "- -");

/**
 * A standalone SVG draws its text in the fonts it was designed in: embed every font file the
 * export may share (`@font-face` with the file as data), and name the fonts it may not in a
 * comment, with where to get them. Fails when a font listed as shareable can't be read.
 */
export async function inlineFonts(svg: string, faces: readonly FontUse[]): Promise<string> {
  if (!faces.length) return svg;
  const shareable = await api.shareableFonts([...faces]);
  const rules = await Promise.all(
    shareable.files.map(async ({ file, face }) => {
      const font = await fetchFontFile(face);
      if (!font) throw new Error(`Font "${face.family}" is no longer installed. Export again.`);
      const [mime, format] = FORMATS[file.ext] ?? ["font/ttf", "truetype"];
      const weight = file.weight[0] === file.weight[1] ? `${file.weight[0]}` : `${file.weight[0]} ${file.weight[1]}`;
      return `@font-face{font-family:${cssString(file.family)};src:url(data:${mime};base64,${base64(font.bytes)}) format("${format}");font-weight:${weight};font-style:${file.italic ? "italic" : "normal"}}`;
    }),
  );
  const notes = [
    ...shareable.notices.map((n) =>
      `<!-- ${xmlComment(`Font "${n.family}" is not included: ${n.reason}.${n.source ? ` Get it from ${n.source}.` : ""}`)} -->`,
    ),
    ...shareable.files.flatMap(({ file }) => (file.oversizedKerning ? [`<!-- ${xmlComment(kerningNote(file))} -->`] : [])),
  ];
  if (!rules.length && !notes.length) return svg;
  const style = rules.length ? `<defs><style>${rules.join("")}</style></defs>` : "";
  const open = svg.indexOf(">", svg.indexOf("<svg")) + 1;
  return `${svg.slice(0, open)}${notes.join("")}${style}${svg.slice(open)}`;
}
