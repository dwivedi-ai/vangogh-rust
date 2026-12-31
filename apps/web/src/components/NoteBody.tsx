import { Fragment, useState, type ReactNode } from "react";
import { hrefFor } from "../navigation";

/** Only locally generated asset pins become links. Arbitrary URLs and
 * portable Markdown stay inert. */
export function AssetReference({ projectId, text }: { projectId?: string | null; text: string }) {
  if (!projectId || !/^asset:[0-9A-HJKMNP-TV-Z]{26}@[a-f0-9]{64}$/i.test(text)) return <>{text}</>;
  const href = hrefFor({ to: "/projects/$projectId", params: { projectId }, search: { asset: text }, hash: "assets" });
  return <a className="act-link" href={href} title={text}>View asset · {text.slice(-64, -52)}</a>;
}

/** A structured target uses stable file and layer IDs. Ignore timestamps
 * or prose following the layer list. */
export function LayerLinks({ scope, ids }: { scope: string | null; ids?: readonly string[] }) {
  const [limit, show] = useState(10);
  const target = scope?.match(/^File ([0-9A-HJKMNP-TV-Z]{26}) · Layers ([0-9:, ]+)/);
  const fileId = target?.[1];
  const layers = ids ?? target?.[2]?.match(/\d+:\d+/g);
  if (!fileId || !layers?.length) return null;
  return <div className="guidance-actions">
    {[...new Set(layers.slice(0, limit))].map((node) => <a key={node} className="act-link"
      href={hrefFor({ to: "/files/$fileId", params: { fileId }, search: { node } })}>Layer {node}</a>)}
    {layers.length > limit && <button type="button" className="act-link" onClick={() => show(limit + 10)}>More layers</button>}
  </div>;
}

/** The note's Markdown after its frontmatter: headings, paragraphs, lists and tables (the note format). */
export function NoteBody({ markdown, projectId }: { markdown: string; projectId?: string | null }) {
  const header = markdown.match(/^---\n[\s\S]*?\n---\n/)?.[0] ?? "";
  const applies = header.match(/^applies_to: \[(.+)\]$/m)?.[1];
  const lines = markdown.slice(header.length).split("\n");
  const out: ReactNode[] = [];
  if (applies) {
    out.push(<p key="scope" className="u-muted">Applies to {applies}</p>);
    if (projectId) applies.split(/,\s*(?=File )/).forEach((scope, n) => out.push(<LayerLinks key={`layers${n}`} scope={scope} />));
  }
  /** Consecutive lines from `i` that start with `prefix`. */
  const run = (i: number, prefix: string) => {
    const got: string[] = [];
    for (let line = lines[i]; line !== undefined && line.startsWith(prefix); line = lines[i + got.length]) got.push(line);
    return got;
  };
  let i = 0;
  while (i < lines.length) {
    const line = lines[i] ?? "";
    if (!line.trim()) {
      i++;
    } else if (line.startsWith("## ")) {
      out.push(<h3 key={i}>{line.slice(3).trim()}</h3>);
      i++;
    } else if (line.startsWith("|")) {
      const block = run(i, "|");
      const rows = block
        .map((l) => l.slice(1, -1).split(/(?<!\\)\|/).map((c) => c.trim().replace(/\\\|/g, "|")))
        .filter((cells) => !cells.every((c) => /^-+$/.test(c)));
      const [head = [], ...rest] = rows;
      out.push(
        <table key={i} className="research-note__table">
          <thead>
            <tr>{head.map((c, j) => <th key={j}>{c}</th>)}</tr>
          </thead>
          <tbody>
            {rest.map((r, k) => (
              <tr key={k}>{r.map((c, j) => <td key={j}>{c}</td>)}</tr>
            ))}
          </tbody>
        </table>,
      );
      i += block.length;
    } else if (line.startsWith("- ")) {
      const block = run(i, "- ");
      out.push(
        <ul key={i}>
          {block.map((t, j) => (
            <li key={j}><AssetReference projectId={projectId} text={t.slice(2)} /></li>
          ))}
        </ul>,
      );
      i += block.length;
    } else {
      out.push(<p key={i}>{line}</p>);
      i++;
    }
  }
  return <Fragment>{out}</Fragment>;
}
