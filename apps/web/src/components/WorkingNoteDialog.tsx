import { Button, Dialog, DialogContent, Field, Skeleton } from "@vangogh/ui";
import { IconWorkingNote } from "@vangogh/ui/icons";
import { useId, useState } from "react";
import type { SessionInfo } from "../api";
import { errorMessage, useWorkingNote } from "../api/queries";
import { providerName } from "../state/app";

/** Fetch only when opened. The revision stays attached to the local draft
 * if a second tab or a running agent updates this conversation. */
export function WorkingNoteDialog({ projectId, session, readOnly, close }: {
  projectId: string; session: Pick<SessionInfo, "id" | "name">; readOnly: boolean; close: () => void;
}) {
  const id = useId();
  const { note, save } = useWorkingNote(projectId, session.id);
  const [draft, setDraft] = useState<{ revision: string; text: string }>();
  const current = note.data;
  const text = draft?.text ?? current?.text ?? "";
  const stale = draft && draft.revision !== current?.revision;
  const clear = !text.trim();
  return (
    <Dialog open onOpenChange={(open) => { if (!open && !save.isPending) close(); }}>
      <DialogContent title="Working note" icon={<IconWorkingNote />} iconTone="ai" width="large"
        description={`Only agents in “${session.name}” see this note once you save and share it. Project memory stays separate.`}
        footer={<>
          <Button variant="ghost" disabled={save.isPending} onClick={close}>{readOnly ? "Close" : "Cancel"}</Button>
          {!readOnly && current && (
            <Button variant={clear ? "danger" : "primary"} loading={save.isPending}
              disabled={!!stale || note.isFetching || (clear ? !current.text : !current.provider && text === current.text)}
              onClick={() => save.mutate({ text, revision: current.revision }, { onSuccess: close })}>
              {clear ? "Clear note" : "Save and share"}
            </Button>
          )}
        </>}>
        {note.isPending && <Skeleton width="100%" height="var(--ui-size-110)" />}
        {note.error && <p role="alert" className="dialog-note" data-tone="danger">{errorMessage(note.error)}</p>}
        {current && <>
          {current.provider && <p>Written by {providerName(current.provider)}. Other agents won’t receive it until you save and share.</p>}
          <Field label="Progress and open questions" htmlFor={id}>
            <textarea className="guidance-input" id={id} rows={7} value={text} readOnly={readOnly} maxLength={2000}
              disabled={save.isPending} onChange={(e) => setDraft({ revision: draft?.revision ?? current.revision, text: e.target.value })} />
          </Field>
          {stale && <section className="dialog-section">
            <p role="alert" className="dialog-note" data-tone="danger">This note changed elsewhere. Your draft is still above.</p>
            <p className="guidance-text dialog-well">{current.text || "Note cleared"}</p>
            <Button className="dialog-section__action" onClick={() => { save.reset(); setDraft(undefined); }}>Use latest note</Button>
          </section>}
        </>}
        {save.error && !stale && <p role="alert" className="dialog-note" data-tone="danger">{errorMessage(save.error)}</p>}
      </DialogContent>
    </Dialog>
  );
}
