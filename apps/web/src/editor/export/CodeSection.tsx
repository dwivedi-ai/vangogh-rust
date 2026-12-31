import type { NodeId } from "@vangogh/engine";
import { Button, IconButton, Select, Skeleton, Spinner, type SelectOption } from "@vangogh/ui";
import { useQueryClient } from "@tanstack/react-query";
import { IconDownload } from "@vangogh/ui/icons";
import { CopiedAnnouncement, CopyGlyph } from "../../components/CopyGlyph";
import { useCopy } from "../../lib/useCopy";
import { useEffect, useMemo, useState } from "react";
import { ApiError, type CodeTarget } from "../../api";
import { errorMessage, keys, refetchAfterEdits, useFileCode } from "../../api/queries";
import { highlight, langOf } from "./codeHighlight";
import { activeSession } from "../doc/useFileSync";
import { download } from "../../lib/download";
import { useEditor } from "../store";
import { codeDownload } from "./codeDownload";

/*
 * Inspect ▸ Code (TODO P7.4): the selected layer as code from the local server's
 * generator (`GET /api/files/:id/code`, vangogh-codegen with the document's auto layout), like
 * Figma's Dev Mode code panel — a remembered language, files as tabs, line numbers, syntax
 * colors, copy and download (the code with its images and the fonts it may share). Follows
 * edits: refetched once a burst of changes settles.
 */

const CODE_TARGETS: SelectOption<CodeTarget>[] = [
  { value: "react", label: "React", hint: "TSX + CSS modules" },
  { value: "html", label: "HTML + CSS" },
  { value: "tailwind", label: "Tailwind" },
  { value: "swiftui", label: "SwiftUI" },
  { value: "compose", label: "Compose" },
  { value: "ir", label: "UI IR", hint: "JSON" },
];

/** Code lines longer than this many are cut (a whole-file screen can be thousands of lines). */
const MAX_LINES = 4000;

function CodeBlock({ path, contents }: { path: string; contents: string }) {
  const lines = useMemo(() => highlight(contents.replace(/\n$/, ""), langOf(path)), [path, contents]);
  const shown = lines.slice(0, MAX_LINES);
  return (
    <pre className="code-block u-mono" aria-label={`${path} source`} tabIndex={0} style={{ ["--code-gutter" as string]: `${String(lines.length).length}ch` }}>
      <code>
        {shown.map((line, i) => (
          <span className="code-block__line" key={i}>
            <span className="code-block__num" aria-hidden="true">
              {i + 1}
            </span>
            <span className="code-block__text">
              {line.map((t, j) =>
                t.kind ? (
                  <span key={j} className={`tok-${t.kind}`}>
                    {t.text}
                  </span>
                ) : (
                  t.text
                ),
              )}
              {"\n"}
            </span>
          </span>
        ))}
        {lines.length > MAX_LINES ? <span className="code-block__more">… {lines.length - MAX_LINES} more lines (download to see all)</span> : null}
      </code>
    </pre>
  );
}

export function CodeSection({ id }: { id: NodeId }) {
  const fileId = activeSession()?.fileId ?? "";
  const target = useEditor((s) => s.codeTarget);
  const setTarget = useEditor((s) => s.setCodeTarget);
  const qc = useQueryClient();
  useEffect(() => {
    const session = activeSession();
    return session && fileId ? refetchAfterEdits(qc, session, keys.fileCodes(fileId)) : undefined;
  }, [qc, fileId]);
  const q = useFileCode(fileId, id, target);
  const files = q.data?.files ?? [];
  const [picked, setPicked] = useState(0);
  const file = files[Math.min(picked, files.length - 1)];

  // Copy confirms in place: the icon turns into a check for a moment (no toast).
  const { copied, copy: copyText } = useCopy();
  const copy = async () => { if (file) await copyText(file.contents); };
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const save = async () => {
    if (!q.data || saving) return;
    setSaving(true);
    setSaveError(null);
    try {
      const out = await codeDownload(fileId, q.data);
      download(out.blob, out.name);
    } catch (err) {
      setSaveError(`Download failed: ${errorMessage(err)}`);
    } finally {
      setSaving(false);
    }
  };

  const notRenderable = q.error instanceof ApiError && q.error.code === "not_renderable";
  return (
    <section className="code-section" aria-label="Code">
      <div className="code-section__head">
        <span className="inspect__label">Code</span>
        {q.isFetching && !q.isPending ? <Spinner label="Updating code" /> : null}
        <span className="code-section__actions">
          <Select ariaLabel="Code language" variant="ghost" align="end" value={target} options={CODE_TARGETS} onChange={(t) => {
              setTarget(t);
              setPicked(0);
            }}
          />
          <IconButton label={file ? `Copy ${file.path}` : "Copy"} icon={<CopyGlyph copied={copied} />} size="sm" disabled={!file} onClick={() => void copy()} />
          <CopiedAnnouncement copied={copied} />
          <IconButton
            label={files.length > 1 || q.data?.assets.length ? "Download all files" : "Download"}
            icon={saving ? <Spinner label="Preparing download" /> : <IconDownload />}
            size="sm"
            disabled={!files.length || saving}
            onClick={() => void save()}
          />
        </span>
      </div>
      {saveError ? (
        <div className="code-section__error" role="alert">
          <p>{saveError}</p>
        </div>
      ) : null}
      {files.length > 1 ? (
        <div className="code-section__files" role="tablist" aria-label="Files">
          {files.map((f, i) => (
            <button key={f.path} type="button" role="tab" aria-selected={f === file} className="code-section__file u-mono" onClick={() => setPicked(i)}>
              {f.path}
            </button>
          ))}
        </div>
      ) : null}
      {q.isPending ? (
        <div className="code-block code-block--loading" aria-busy="true">
          <Skeleton width="62%" height="var(--ui-size-10)" />
          <Skeleton width="80%" height="var(--ui-size-10)" />
          <Skeleton width="45%" height="var(--ui-size-10)" />
        </div>
      ) : q.isError ? (
        <div className="code-section__error" role="alert">
          <p>{notRenderable ? "Select a layer on the page to see its code." : errorMessage(q.error)}</p>
          {notRenderable ? null : (
            <Button size="sm" variant="secondary" onClick={() => void q.refetch()}>
              Try again
            </Button>
          )}
        </div>
      ) : file ? (
        <div className="code-section__body" data-stale={q.isPlaceholderData || undefined}>
          <CodeBlock path={file.path} contents={file.contents} />
        </div>
      ) : null}
    </section>
  );
}
