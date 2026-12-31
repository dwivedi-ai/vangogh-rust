import { Badge, Button, EmptyState, Skeleton } from "@vangogh/ui";
import { IconFindFile } from "@vangogh/ui/icons";
import { NoteBody } from "../../components/NoteBody";
import type { NoteInfo } from "../../api";
import { errorMessage, useResearchNote, useResearchNotes } from "../../api/queries";
import { useEditor } from "../store";

/*
 * Libraries ▸ Research: the project's research notes (`.vangogh/research/`, written by research
 * sessions; S4.6c) — the project's library of what it learned, next to its design libraries.
 * Design runs read them too. A note opens in a reader here.
 */

export function ResearchNotes({ onOpen }: { onOpen: (id: string) => void }) {
  const projectId = useEditor((s) => s.projectId);
  const notes = useResearchNotes(projectId);
  if (notes.isLoading) return <Skeleton width="100%" height="var(--ui-size-48)" />;
  if (notes.isError) return <EmptyState title="Couldn't load the research notes" description={errorMessage(notes.error)} action={<Button onClick={() => void notes.refetch()}>Try again</Button>} />;
  const list = notes.data ?? [];
  if (!list.length)
    return (
      <EmptyState
        icon={<IconFindFile />}
        title="No research notes yet"
        description="Research sessions (Sessions ▸ New ▸ Research) save what they find here, and design runs use it."
      />
    );
  return (
    <section className="research-list" aria-label="Research">
      {list.map((n) => (
        <NoteRow key={n.id} note={n} onOpen={() => onOpen(n.id)} />
      ))}
    </section>
  );
}

function NoteRow({ note, onOpen }: { note: NoteInfo; onOpen: () => void }) {
  return (
    <div className="skill-row" data-superseded={note.status !== "current" || undefined}>
      <button type="button" className="skill-row__main" onClick={onOpen} title={`Open ${note.id}`}>
        <IconFindFile className="skill-row__icon" />
        <span className="skill-row__text">
          <span className="skill-row__name">
            <span className="u-mono">{note.id}</span> {note.title}
          </span>
          <span className="skill-row__desc">{note.answer}</span>
        </span>
      </button>
    </div>
  );
}

export function NoteReader({ id }: { id: string }) {
  const projectId = useEditor((s) => s.projectId);
  const q = useResearchNote(projectId, id);
  return (
    <article className="research-note" aria-label={q.data?.note.title ?? id}>
      {q.isLoading ? (
        <>
          <Skeleton width="70%" height="var(--ui-size-12)" />
          <Skeleton width="100%" height="var(--ui-size-160)" />
        </>
      ) : q.isError || !q.data ? (
        <EmptyState title="Couldn't open this note" description={errorMessage(q.error)} />
      ) : (
        <>
          <h2 className="research-note__title">{q.data.note.title}</h2>
          <p className="research-note__meta">
            <Badge>{q.data.note.confidence} confidence</Badge>
            <span className="u-muted">
              {q.data.note.status} · {q.data.note.created}
            </span>
          </p>
          <p className="research-note__question">{q.data.note.question}</p>
          <NoteBody projectId={projectId} markdown={q.data.content} />
        </>
      )}
    </article>
  );
}
