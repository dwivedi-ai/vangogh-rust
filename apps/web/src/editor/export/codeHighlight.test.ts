import { describe, expect, it } from "vitest";
import { highlight, langOf, type Token, type TokenKind } from "./codeHighlight";

/** `text:kind` for the highlighted tokens of one line. */
const marks = (line: Token[]) => line.filter((t) => t.kind).map((t) => `${t.text}:${t.kind}`);
const kinds = (code: string, lang: Parameters<typeof highlight>[1], kind: TokenKind) =>
  highlight(code, lang).flat().filter((t) => t.kind === kind).map((t) => t.text);

describe("langOf", () => {
  it("maps codegen's file names to languages", () => {
    expect(["Login.tsx", "Login.module.css", "index.html", "LoginView.swift", "Login.kt", "ir.json", "README"].map(langOf)).toEqual([
      "tsx",
      "css",
      "html",
      "swift",
      "kotlin",
      "json",
      "text",
    ]);
  });
});

describe("highlight", () => {
  it("keeps every character, line by line", () => {
    const code = 'import styles from "./Login.module.css";\n\nexport function Login() {\n  return <div className={styles.root}>Hi</div>;\n}\n';
    const lines = highlight(code, "tsx");
    expect(lines.map((l) => l.map((t) => t.text).join("")).join("\n")).toBe(code);
    expect(lines).toHaveLength(6);
    expect(lines[1]).toEqual([]);
    expect(marks(lines[0]!)).toEqual(["import:keyword", "from:keyword", '"./Login.module.css":string']);
    expect(marks(lines[2]!)).toEqual(["export:keyword", "function:keyword", "Login:type"]);
    expect(marks(lines[3]!)).toEqual(["return:keyword", "<div:tag", "className:attr", "</div:tag"]);
  });

  it("css: properties, colors, numbers, selectors, comments", () => {
    const lines = highlight(".root {\n  display: flex;\n  gap: 12px;\n  color: #1473E6;\n  /* note */\n}", "css");
    expect(marks(lines[0]!)).toEqual([".root:tag"]);
    expect(marks(lines[1]!)).toEqual(["display:prop"]);
    expect(marks(lines[2]!)).toEqual(["gap:prop", "12px:number"]);
    expect(marks(lines[3]!)).toEqual(["color:prop", "#1473E6:number"]);
    expect(marks(lines[4]!)).toEqual(["/* note */:comment"]);
  });

  it("html: tags, attributes, strings, inline styles", () => {
    const lines = highlight('<div data-node-id="1:2" style="gap: 8px">Text</div>', "html");
    expect(marks(lines[0]!)).toEqual(["<div:tag", "data-node-id:attr", '"1:2":string', "style:attr", '"gap: 8px":string', ">:tag", "</div:tag", ">:tag"]);
  });

  it("swift and kotlin: keywords, types, attributes, numbers", () => {
    expect(marks(highlight("struct LoginView: View {\n  var body: some View {", "swift")[0]!)).toEqual(["struct:keyword", "LoginView:type", "View:type"]);
    expect(kinds("HStack(alignment: .top, spacing: 12)", "swift", "number")).toEqual(["12"]);
    expect(kinds("#Preview {", "swift", "keyword")).toEqual(["#Preview"]);
    expect(kinds("@Composable\nfun Login() { Row(Modifier.padding(16.dp)) }", "kotlin", "keyword")).toEqual(["@Composable", "fun"]);
    expect(kinds("Row(Modifier.padding(16.dp))", "kotlin", "type")).toEqual(["Row", "Modifier"]);
  });

  it("multi-line comments and template strings split per line", () => {
    const lines = highlight("/* a\nb */ x\nconst s = `1\n2`;", "tsx");
    expect(lines.map(marks)).toEqual([["/* a:comment"], ["b */:comment"], ["const:keyword", "`1:string"], ["2`:string"]]);
  });

  it("json: keys vs values", () => {
    expect(marks(highlight('{"kind": "stack", "gap": 8, "wrap": false}', "json")[0]!)).toEqual(['"kind":prop', '"stack":string', '"gap":prop', "8:number", '"wrap":prop', "false:keyword"]);
  });

  it("an unterminated string or comment runs to the end without hanging", () => {
    expect(marks(highlight('a = "open', "tsx")[0]!)).toEqual(['"open:string']);
    expect(highlight("/* never closed\nstill", "css").flat().every((t) => t.kind === "comment")).toBe(true);
    expect(highlight("", "tsx")).toEqual([[]]);
    expect(highlight("plain words", "text")).toEqual([[{ text: "plain words" }]]);
  });
});
