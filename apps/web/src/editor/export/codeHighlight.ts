/*
 * A small syntax highlighter for Inspect ▸ Code: the languages vangogh-codegen writes (TSX, CSS,
 * HTML, SwiftUI, Compose, JSON). One pass over the text with ordered, sticky rules; tokens that
 * span lines (block comments, template strings) are split per line for rendering.
 */

type CodeLang = "tsx" | "css" | "html" | "swift" | "kotlin" | "json" | "text";
export type TokenKind = "comment" | "string" | "number" | "keyword" | "type" | "tag" | "attr" | "prop";
export type Token = { text: string; kind?: TokenKind };

export function langOf(path: string): CodeLang {
  const ext = path.slice(path.lastIndexOf(".") + 1).toLowerCase();
  if (["tsx", "ts", "jsx", "js"].includes(ext)) return "tsx";
  if (ext === "css") return "css";
  if (ext === "html" || ext === "htm") return "html";
  if (ext === "swift") return "swift";
  if (ext === "kt" || ext === "kts") return "kotlin";
  if (ext === "json") return "json";
  return "text";
}

const KEYWORDS: Record<CodeLang, ReadonlySet<string>> = {
  tsx: new Set("import export from default function return const let var if else for while new type interface extends as typeof keyof null undefined true false this class".split(" ")),
  swift: new Set("import struct var let func return some if else for in true false nil private public static self init extension enum case switch guard".split(" ")),
  kotlin: new Set("import package fun val var return if else for in true false null private public object class data when is as".split(" ")),
  css: new Set(["important"]),
  html: new Set(),
  json: new Set(["true", "false", "null"]),
  text: new Set(),
};

type Rule = [RegExp, TokenKind | null];

const STRINGS: Rule[] = [
  [/"(?:\\.|[^"\\\n])*"?/y, "string"],
  [/'(?:\\.|[^'\\\n])*'?/y, "string"],
];
const NUMBER: Rule = [/-?\b\d+(?:\.\d+)?(?:px|%|em|rem|dp|sp|f|deg|ms|s)?\b/y, "number"];
const LINE_COMMENT: Rule = [/\/\/[^\n]*/y, "comment"];
const BLOCK_COMMENT: Rule = [/\/\*[\s\S]*?(?:\*\/|$)/y, "comment"];
const IDENT: Rule = [/[A-Za-z_$@][\w$]*/y, null];

const RULES: Record<CodeLang, Rule[]> = {
  tsx: [
    LINE_COMMENT,
    BLOCK_COMMENT,
    ...STRINGS,
    [/`(?:\\.|[^`\\])*`?/y, "string"],
    [/<\/?[A-Za-z][\w.]*/y, "tag"],
    [/[A-Za-z_][\w-]*(?==)/y, "attr"],
    NUMBER,
    IDENT,
  ],
  css: [
    BLOCK_COMMENT,
    ...STRINGS,
    [/#[0-9a-fA-F]{3,8}\b/y, "number"],
    [/--?[A-Za-z][\w-]*(?=\s*:)/y, "prop"],
    [/[a-z][\w-]*(?=\s*:[^:])/y, "prop"],
    [/[.#][A-Za-z_][\w-]*/y, "tag"],
    NUMBER,
    IDENT,
  ],
  html: [
    [/<!--[\s\S]*?(?:-->|$)/y, "comment"],
    ...STRINGS,
    [/<\/?[A-Za-z][\w-]*|\/?>/y, "tag"],
    [/[A-Za-z_:][\w:-]*(?==)/y, "attr"],
    [/#[0-9a-fA-F]{3,8}\b/y, "number"],
    [/[a-z][\w-]*(?=\s*:[^:])/y, "prop"],
    NUMBER,
    IDENT,
  ],
  swift: [LINE_COMMENT, BLOCK_COMMENT, ...STRINGS, [/@\w+|#\w+/y, "keyword"], NUMBER, IDENT],
  kotlin: [LINE_COMMENT, BLOCK_COMMENT, ...STRINGS, [/@\w+/y, "keyword"], NUMBER, IDENT],
  json: [[/"(?:\\.|[^"\\\n])*"(?=\s*:)/y, "prop"], ...STRINGS, NUMBER, IDENT],
  text: [],
};

/** Tokens of `code`, per line (every line present, empty lines as `[]`). */
export function highlight(code: string, lang: CodeLang): Token[][] {
  const flat: Token[] = [];
  const rules = RULES[lang];
  const keywords = KEYWORDS[lang];
  let plain = "";
  const flush = () => {
    if (plain) flat.push({ text: plain });
    plain = "";
  };
  let i = 0;
  outer: while (i < code.length) {
    for (const [re, kind] of rules) {
      re.lastIndex = i;
      const m = re.exec(code);
      if (!m || m[0].length === 0) continue;
      const text = m[0];
      let k: TokenKind | undefined = kind ?? undefined;
      if (!kind) {
        // Identifiers: keywords, and capitalized names (types, views) in typed languages. In TSX
        // only declared or called ones: capitalized words in JSX text are just text.
        if (keywords.has(text.replace(/^@/, ""))) k = "keyword";
        else if (/^[A-Z]/.test(text) && (lang === "swift" || lang === "kotlin" || (lang === "tsx" && code[i + text.length] === "("))) k = "type";
      }
      if (k) {
        flush();
        flat.push({ text, kind: k });
      } else plain += text;
      i += text.length;
      continue outer;
    }
    plain += code[i];
    i += 1;
  }
  flush();
  const lines: Token[][] = [[]];
  for (const t of flat) {
    const parts = t.text.split("\n");
    parts.forEach((p, n) => {
      if (n > 0) lines.push([]);
      if (p) lines[lines.length - 1]!.push(t.kind ? { text: p, kind: t.kind } : { text: p });
    });
  }
  return lines;
}
