import { Button, Dialog, DialogContent } from "@vangogh/ui";
import { IconEvidence } from "@vangogh/ui/icons";
import { Fragment, useState } from "react";
import type { ProjectDecision } from "../api";
import { errorMessage, useResearchNote } from "../api/queries";
import { hrefFor } from "../navigation";
import { AssetReference, LayerLinks, NoteBody } from "./NoteBody";

/** Recognize only the project's own reference forms. Never preview or
 * make arbitrary source text into a web request. */
export function DecisionEvidence({ projectId, decision: { source, scope, layers } }: { projectId: string; decision: ProjectDecision }) {
  const [selected, setSelected] = useState<string | null>(null);
  const parts = source?.split(" · ") ?? [];
  const file = parts.find((part) => /^File [0-9A-HJKMNP-TV-Z]{26}$/.test(part))?.slice(5);
  const session = parts.find((part) => /^Thread [0-9A-HJKMNP-TV-Z]{26}$/.test(part))?.slice(7);
  function reference(part: string) {
    if (/^R-\d{3,}$/.test(part)) {
      return <button type="button" className="act-link" onClick={() => setSelected(part)}>{part}</button>;
    }
    if (file && (part === `File ${file}` || (session && part === `Thread ${session}`))) {
      const search = part.startsWith("Thread ") ? { session } : undefined;
      return <a className="act-link" href={hrefFor({ to: "/files/$fileId", params: { fileId: file }, search })}>{part}</a>;
    }
    return <AssetReference projectId={projectId} text={part} />;
  }
  return <>
    {source && <p className="u-muted">Evidence · {parts.map((part, i) => (
      <Fragment key={i}>{i > 0 && " · "}{reference(part)}</Fragment>
    ))}</p>}
    <LayerLinks scope={scope} ids={layers} />
    {selected && <EvidenceDialog projectId={projectId} selected={selected} close={() => setSelected(null)} />}
  </>;
}

function EvidenceDialog({ projectId, selected, close }: { projectId: string; selected: string; close: () => void }) {
  const note = useResearchNote(projectId, selected);
  return <Dialog open onOpenChange={(open) => { if (!open) close(); }}>
    <DialogContent title={note.data?.note.title || selected} icon={<IconEvidence />} width="wide"
      description={note.data ? `${selected} · ${note.data.note.created} · ${note.data.note.confidence} confidence` : "Project research"}
      footer={<Button onClick={close}>Close</Button>}>
      {note.isPending && <p role="status">Loading evidence…</p>}
      {note.error && <p role="alert" className="dialog-note" data-tone="danger">{errorMessage(note.error)}</p>}
      {note.data && <article className="research-note">
        <NoteBody projectId={projectId} markdown={note.data.content} />
      </article>}
    </DialogContent>
  </Dialog>;
}
