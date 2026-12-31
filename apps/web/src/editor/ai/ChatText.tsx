import { Fragment, type ReactNode } from "react";

/**
 * A model's reply as the person should read it. Models write Markdown; shown raw, its marks
 * (`**Ready for review**`) read as noise (creator, 2026-12-15). Line breaks and paragraphs keep the
 * reply's own layout (the text stays `pre-wrap`); inline emphasis becomes emphasis, and the
 * syntax that has no place in prose goes away:
 * - `**strong**` / `__strong__` → bold; `*em*` / `_em_` → italic;
 * - `` `code` `` → its text (no monospace in prose: design learnings 8);
 * - `# Heading` lines → a bold line.
 * Links and HTML stay inert text (`transcript.ts`: provider text never becomes markup).
 */
export function ChatText({ text }: { text: string }) {
  const lines = text.split("\n");
  return (
    <>
      {lines.map((line, i) => {
        const heading = line.match(/^\s{0,3}#{1,6}\s+(.*?)\s*#*\s*$/);
        return (
          <Fragment key={i}>
            {i > 0 ? "\n" : null}
            {heading ? <strong>{inline(heading[1]!)}</strong> : inline(line)}
          </Fragment>
        );
      })}
    </>
  );
}

const TOKEN = /`([^`\n]+)`|\*\*(?=\S)(.+?)(?<=\S)\*\*|__(?=\S)(.+?)(?<=\S)__|(?<![\w*])\*(?=[^\s*])(.+?)(?<=[^\s*])\*(?![\w*])|(?<![\w_])_(?=[^\s_])(.+?)(?<=[^\s_])_(?![\w_])/g;

/** One line's inline marks. */
function inline(line: string): ReactNode[] {
  const out: ReactNode[] = [];
  let last = 0;
  for (const m of line.matchAll(TOKEN)) {
    const at = m.index;
    if (at > last) out.push(line.slice(last, at));
    const [, code, strong, strong2, em, em2] = m;
    if (code !== undefined) out.push(code);
    else if (strong !== undefined || strong2 !== undefined) out.push(<strong key={at}>{inline(strong ?? strong2!)}</strong>);
    else out.push(<em key={at}>{inline(em ?? em2!)}</em>);
    last = at + m[0].length;
  }
  if (last < line.length) out.push(line.slice(last));
  return out;
}
