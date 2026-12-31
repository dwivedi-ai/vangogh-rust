import { useNavigate } from "../navigation";
import { Button, EmptyState, IconButton, Input, Skeleton, Tooltip } from "@vangogh/ui";
import { IconAlert, IconArchive, IconArrowLeft, IconBranch, IconCheck, IconEllipse, IconLayers, IconPlus, IconSearch, IconSessions, IconWorkingNote } from "@vangogh/ui/icons";
import { CollectionEmpty } from "./CollectionEmpty";
import { useApp } from "../state/app";
import { useState, type ReactNode } from "react";
import type { FileMeta, SessionInfo } from "../api";
import { WorkingNoteDialog } from "./WorkingNoteDialog";
import { errorMessage } from "../api/queries";
import { useSessionList } from "./useSessionList";
import { sessionOutcome, type OutcomeTone } from "../lib/sessions";
import { plural } from "../lib/text";
import { relativeTime } from "../lib/time";

/*
 * Project ▸ Sessions (docs/15 § 2, docs/16 § Sessions): every AI session in the project, most
 * recently active first. A row opens the session in the file it last worked on (or the project's
 * first file), where it can be continued.
 *
 * Q-04 887:251: a flat full-width list. Each row is one resume target (conversation icon, name, a
 * distinct last prompt, file · runs · time) with the outcome in its own track; the working note is a
 * separate 32 px key beside it.
 */

const OUTCOME_ICON: Record<OutcomeTone, ReactNode> = {
  review: <IconLayers />, success: <IconCheck />, ai: <IconEllipse />, danger: <IconAlert />, neutral: null,
};

export function ProjectSessions({ projectId, files, readOnly = false }: {
  projectId: string; files: readonly FileMeta[] | undefined; readOnly?: boolean;
}) {
  const { sessions, all, list, q, search, archived, archivedCount, toggle, more } = useSessionList(projectId);
  const navigate = useNavigate();
  const [working, setWorking] = useState<SessionInfo | null>(null);
  const fileName = (id: string) => files?.find((f) => f.id === id)?.name;
  const target = (s: SessionInfo) => [...s.fileIds].reverse().find((id) => fileName(id)) ?? files?.[0]?.id;
  const open = (s: SessionInfo) => {
    const fileId = target(s);
    if (fileId) void navigate({ to: "/files/$fileId", params: { fileId }, search: { session: s.id } });
  };

  if (sessions.isError) {
    return <EmptyState icon={<IconAlert />} title="Couldn't load sessions" description={errorMessage(sessions.error)} action={<Button onClick={() => void sessions.refetch()}>Try again</Button>} />;
  }
  if (!sessions.isPending && all.length === 0) {
    const latest = files?.length ? [...files].sort((a, b) => (b.lastOpenedAt ?? b.updatedAt).localeCompare(a.lastOpenedAt ?? a.updatedAt))[0] : undefined;
    // Open the file with AI chat showing, as Screens ▸ Add to session does.
    // The editor store loads with the editor, not with the workspace pages.
    const start = async () => {
      if (!latest) return;
      const { useEditor } = await import("../editor/store");
      const editor = useEditor.getState();
      editor.setFile(projectId, latest.id);
      editor.setRightTab("ai");
      useEditor.setState({ sessionOpen: true });
      void navigate({ to: "/files/$fileId", params: { fileId: latest.id } });
    };
    return (
      <CollectionEmpty action={readOnly ? undefined : latest ? (
        <Button variant="primary" icon={<IconSessions />} onClick={() => void start()} title={`Opens “${latest.name}” with AI chat`}>Start a session</Button>
      ) : (
        <Button variant="primary" icon={<IconPlus />} onClick={() => useApp.getState().openNewFile(projectId)}>New file</Button>
      )}>
        Open a file and start a session in AI chat.
      </CollectionEmpty>
    );
  }
  return (
    <div className="act psess">
      {working && <WorkingNoteDialog projectId={projectId} session={working} readOnly={readOnly} close={() => setWorking(null)} />}
      <div className="act__bar">
        <div className="psess__search">
          <Input icon={<IconSearch />} placeholder="Search sessions" aria-label="Search sessions" value={q} onChange={(e) => search(e.target.value)} />
        </div>
        <span className="act__sp" />
        {archivedCount > 0 || archived ? (
          <Button variant="ghost" size="sm" icon={archived ? <IconArrowLeft /> : <IconArchive />} aria-pressed={archived} onClick={toggle}>
            {archived ? "Back to sessions" : `Archived (${archivedCount})`}
          </Button>
        ) : null}
      </div>
      {sessions.isPending ? (
        <ul className="psess-list" aria-busy="true" aria-label="Sessions">
          {[0, 1, 2].map((i) => (
            <li key={i} className="psess-row">
              <span className="psess-row__open">
                <Skeleton width="var(--ui-size-20)" height="var(--ui-size-20)" radius="var(--ui-radius-control)" />
                <span className="psess-row__text">
                  <Skeleton width={`${40 - i * 8}%`} height="var(--ui-size-12)" />
                  <Skeleton width="20%" height="var(--ui-size-10)" />
                </span>
              </span>
            </li>
          ))}
        </ul>
      ) : list.length === 0 ? (
        <p className="psess__note">{q ? `No sessions match “${q}”.` : "No archived sessions."}</p>
      ) : (
        <ul className="psess-list" aria-label={archived ? "Archived sessions" : "Sessions"}>
          {list.map((s) => {
            const fileId = target(s);
            const where = s.fileIds.map(fileName).filter(Boolean);
            const outcome = sessionOutcome(s);
            const prompt = s.lastPrompt && s.lastPrompt !== s.name ? s.lastPrompt : null;
            // The run count once there is a result to count toward (a pending review states its own number).
            const runs = s.runCount && s.state !== "review" && s.state !== "running" ? plural(s.runCount, "run") : null;
            return (
              <li key={s.id} className="psess-row" data-archived={s.archived || undefined}>
                <button type="button" className="psess-row__open" disabled={!fileId} onClick={() => open(s)}
                  title={fileId ? `Open in “${fileName(fileId) ?? "file"}”` : "This project has no files"}>
                  <IconSessions className="psess-row__icon" aria-hidden="true" />
                  <span className="psess-row__text">
                    <span className="psess-row__title u-truncate">
                      {s.forkOf ? <IconBranch className="psess-row__fork" aria-label="Fork" /> : null}
                      {s.name}
                    </span>
                    {prompt ? <span className="psess-row__prompt u-truncate">{prompt}</span> : null}
                    <span className="psess-row__meta">
                      {[where.length ? where.join(", ") : null, runs].filter(Boolean).map((part) => <span key={part}>{part}</span>)}
                      <span>{relativeTime(s.updatedAt)}</span>
                    </span>
                  </span>
                  <span className="psess-row__outcome act-status" data-tone={outcome.tone}>
                    {OUTCOME_ICON[outcome.tone]}
                    {outcome.label}
                  </span>
                </button>
                <Tooltip content="Working note">
                  <IconButton className="psess-row__note" size="sm" icon={<IconWorkingNote />} onClick={() => setWorking(s)}
                    label={`Working note for ${s.name}`} tooltip={false} />
                </Tooltip>
              </li>
            );
          })}
          {more && <li className="psess-list__more"><Button variant="ghost" size="sm" onClick={more}>Show more sessions</Button></li>}
        </ul>
      )}
    </div>
  );
}
