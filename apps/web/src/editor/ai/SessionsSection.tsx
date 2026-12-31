import { isActiveRun, type RunState } from "@vangogh/engine";
import { Button, IconButton, Input, Menu, MenuContent, MenuItem, MenuLabel, MenuSeparator, MenuTrigger, PanelHeader, ScrollArea, Skeleton, Spinner, StatusDot } from "@vangogh/ui";
import { IconArchive, IconArrowLeft, IconBranch, IconClose, IconDownload, IconEditLine, IconFollowUp, IconMore, IconNewSession, IconOff, IconPlus, IconResearch, IconRestore, IconSearch } from "@vangogh/ui/icons";
import { useParams } from "../../navigation";
import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { errorMessage, useAiStatus, useForkSession, useSession, useSessions, useUpdateSession } from "../../api/queries";
import { Composer } from "./Composer";
import { DirectionQueue } from "./Directions";
import { api } from "../../api";
import { type SessionInfo, type SessionRun } from "../../api/types";
import { RenameField, useMenuRename } from "../../components/RenameField";
import { useSessionList } from "../../components/useSessionList";
import { liveState, sessionSummary } from "../../lib/sessions";
import { relativeTime } from "../../lib/time";
import { startNewSession } from "./runs";
import { draftKey } from "./chips";
import { useComposerDraft } from "./composerImages";
import { type ActivitySnapshot } from "../doc/session";
import { docSnapshot, useActivity } from "../doc/useFileSync";
import { transcriptFileName, transcriptMarkdown, transcriptRun, transcriptSteps } from "./transcript";
import { downloadText } from "../../lib/download";
import { RESEARCH_SKILL } from "./skills";
import { openResearchForm, useResearchForm } from "./researchDraft";
import { ResearchForm, ResearchPlanCard } from "./ResearchStart";
import { RuntimeHistory } from "../../components/ModelSelect";
import { useEditor } from "../store";
import { ContextBadge, ContextMeter, ContextSuggestion, contextView } from "./ContextMeter";
import { ContinueList, ContinuityLink, HandoffCard, SwitchSession, continueInNewSession } from "./SessionContinuity";
import { say } from "../messages";

import { RunMessages } from "./RunMessages";
import { SessionRequests } from "./NativeRequests";

/*
 * The Sessions section (docs/15 § 3a, docs/16 § Sessions): the project's AI sessions, each a
 * conversation of runs. Session data comes from the server (`.vangogh/sessions/`); runs on this file
 * are overlaid live from the sync socket (progress, drafts, status).
 */

/** Live runs on this file, by run id. */
function useLiveRuns(): ReadonlyMap<string, RunState> {
  return useActivity(useCallback((s: ActivitySnapshot) => s.runs, []));
}


function SessionRow({ s, active, live, sourceName }: { s: SessionInfo; active: boolean; live: ReadonlyMap<string, RunState>; sourceName?: string }) {
  const openSession = useEditor((st) => st.openSession);
  const st = liveState(s, live);
  return (
    <button type="button" role="option" aria-selected={active} className="sess-row" data-active={active || undefined} data-archived={s.archived || undefined} onClick={() => openSession(s.id)}>
      <StatusDot state={st.state} />
      <span className="sess-row__name" title={s.name}>{s.name}</span>
      <span className="sess-row__time u-muted">{relativeTime(s.updatedAt).replace(" ago", "")}</span>
      <span className="sess-row__meta u-truncate">
        {s.forkOf ? <IconBranch size="var(--ui-size-11)" /> : null}
        {s.archived ? <IconArchive size="var(--ui-size-11)" /> : null}
        <span className="u-truncate">{sessionSummary(s, st, sourceName)}</span>
        <ContextBadge context={s.context} />
      </span>
    </button>
  );
}

function AiStatusNote() {
  const status = useAiStatus();
  if (status.isPending || !status.data) return null;
  const s = status.data;
  // Installed agents report their own availability in the composer status row.
  if (s.available || s.provider || (s.runtimes && Object.keys(s.runtimes).length)) return null;
  return (
    <div className="ai-note" data-tone="off" role="status">
      <IconOff />
      <span>
        <b>Agents unavailable.</b> {s.message}
      </span>
    </div>
  );
}

function SessionList({ projectId }: { projectId: string | undefined }) {
  const { sessions, all, list, q, search, archived, archivedCount, toggle, more } = useSessionList(projectId);
  const activeId = useEditor((s) => s.activeSessionId);
  const live = useLiveRuns();
  return (
    <div className="sess-list">
      <div className="panel-search sess-search">
        <Input icon={<IconSearch />} placeholder="Search sessions" aria-label="Search sessions" value={q} onChange={(e) => search(e.target.value)} />
      </div>
      <div role="listbox" aria-label={archived ? "Archived sessions" : "Sessions"} aria-busy={sessions.isPending || undefined}>
        {sessions.isPending ? (
          [0, 1, 2].map((i) => (
            <div key={i} className="sess-row sess-row--skeleton" aria-hidden="true">
              <Skeleton width="var(--ui-size-8)" height="var(--ui-size-8)" radius="var(--ui-size-4)" />
              <Skeleton width={`${70 - i * 12}%`} height="var(--ui-size-10)" />
              <span />
              <Skeleton width="45%" height="var(--ui-size-8)" className="sess-row__meta" />
            </div>
          ))
        ) : sessions.isError ? (
          <p className="list-note" role="alert">Couldn't load sessions: {errorMessage(sessions.error)}</p>
        ) : (
          list.map((s) => <SessionRow key={s.id} s={s} active={s.id === activeId} live={live} sourceName={s.forkOf ? all.find((x) => x.id === s.forkOf!.sessionId)?.name : undefined} />)
        )}
        {!sessions.isPending && !sessions.isError && list.length === 0 && (q || archived) ? (
          <p className="list-note">{q ? `No sessions match “${q}”.` : "No archived sessions."}</p>
        ) : null}
      </div>
      {!sessions.isPending && !sessions.isError && all.length === 0 ? (
        <div className="sess-cta">
          <p>Start a conversation about this project.</p>
          <button type="button" className="sess-cta__btn" onClick={startNewSession}>
            <IconPlus /> New session
          </button>
        </div>
      ) : null}
      {more && <Button variant="ghost" size="sm" onClick={more}>Show more sessions</Button>}
      {archivedCount > 0 || archived ? (
        <button type="button" className="sess-archived-toggle" onClick={toggle} aria-pressed={archived}>
          {archived ? <IconArrowLeft /> : <IconArchive />}
          {archived ? "Back to sessions" : `Archived (${archivedCount})`}
        </button>
      ) : null}
    </div>
  );
}

/** Stick to the bottom while new content arrives, unless the person scrolled up. */
function useStickToBottom(dep: unknown) {
  const ref = useRef<HTMLDivElement>(null);
  const stuck = useRef(true);
  useLayoutEffect(() => {
    const el = ref.current?.closest(".bui-scroll__viewport") as HTMLElement | null;
    if (el && stuck.current) el.scrollTop = el.scrollHeight;
  }, [dep]);
  useEffect(() => {
    const el = ref.current?.closest(".bui-scroll__viewport") as HTMLElement | null;
    if (!el) return;
    const threshold = parseFloat(getComputedStyle(el).lineHeight);
    const onScroll = () => {
      stuck.current = el.scrollHeight - el.scrollTop - el.clientHeight <= threshold;
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, []);
  return ref;
}

/** E-02: Close AI chat sits with the session's own actions; it returns to Design and to its tab. */
function CloseChat() {
  return <IconButton label="Close AI chat" icon={<IconClose />} onClick={() => {
    useEditor.getState().setRightTab("design");
    requestAnimationFrame(() => document.querySelector<HTMLElement>(".inspector-head [role=tab]")?.focus());
  }} />;
}

function SessionHeader({ session, projectId, fileId, onFork, canFork, onExport }: { session: SessionInfo | null; projectId: string; fileId: string; onFork?: () => void; canFork: boolean; onExport?: () => void }) {
  const { openSession } = useEditor.getState();
  const update = useUpdateSession();
  const [renaming, setRenaming] = useState(false);
  const menuRename = useMenuRename(() => setRenaming(true));
  const usage = contextView(session?.context);
  // A-08: the name opens the session switcher (recent sessions, All sessions); the compact
  // context meter, New and More follow it. No permanent list interrupts the conversation.
  return (
    <div className="sess-head">
      {session && renaming ? (
        <RenameField
          className="sess-head__rename"
          value={session.name}
          ariaLabel="Session name"
          onCommit={(name) => {
            update.mutate({ projectId, id: session.id, patch: { name } });
            setRenaming(false);
          }}
          onCancel={() => setRenaming(false)}
        />
      ) : (
        <SwitchSession name={session?.name ?? "New session"} fileId={fileId} />
      )}
      <span className="sess-head__controls">
        {/* A-09: the meter earns header space only from CONTEXT_SUGGEST_AT; below it, usage is in More. */}
        {usage?.full ? <ContextMeter context={session?.context} /> : null}
        <NewSession />
        {session && (
          <Menu>
            <MenuTrigger asChild>
              <IconButton label="Session actions" icon={<IconMore />} tooltip={false} />
            </MenuTrigger>
            <MenuContent align="end" onCloseAutoFocus={menuRename.onCloseAutoFocus}>
              {usage && !usage.full ? <><MenuLabel>Context {usage.percent}{"\u00a0"}% used · {usage.used} of {usage.window}</MenuLabel><MenuSeparator /></> : null}
              <MenuItem icon={<IconEditLine />} onSelect={menuRename.select}>Rename</MenuItem>
              <MenuItem icon={<IconBranch />} disabled={!canFork || !onFork} onSelect={() => onFork?.()}>Fork from latest</MenuItem>
              <MenuItem icon={<IconFollowUp />} disabled={!canFork} onSelect={() => continueInNewSession(session)}>
                Continue in new session
              </MenuItem>
              <MenuItem icon={<IconDownload />} disabled={!onExport} onSelect={() => onExport?.()}>Export transcript</MenuItem>
              <MenuSeparator />
              {session.archived ? (
                <MenuItem icon={<IconRestore />} onSelect={() => update.mutate({ projectId, id: session.id, patch: { archived: false } })}>Unarchive</MenuItem>
              ) : (
                <MenuItem
                  icon={<IconArchive />}
                  onSelect={() => {
                    update.mutate({ projectId, id: session.id, patch: { archived: true } });
                    openSession(null);
                  }}
                >
                  Archive
                </MenuItem>
              )}
            </MenuContent>
          </Menu>
        )}
        <CloseChat />
      </span>
    </div>
  );
}

function sessionItems(persisted: SessionRun[], live: ReadonlyMap<string, RunState>, sessionId: string | null, older: boolean) {
  const storedIds = new Set(persisted.map((r) => r.runId));
  const out: { id: string; run: SessionRun | null; live: RunState | null }[] = persisted.map((r) => ({ id: r.runId, run: r, live: live.get(r.runId) ?? null }));
  if (sessionId) {
    for (const r of live.values()) {
      if (r.info.sessionId !== sessionId || storedIds.has(r.info.runId)) continue;
      // Earlier completed runs still in the socket must not jump to the bottom.
      if (older && persisted[0] && r.info.createdAt < persisted[0].createdAt) continue;
      out.push({ id: r.info.runId, run: null, live: r });
    }
  }
  return out;
}

function SessionView({ sessionId, projectId, fileId }: { sessionId: string | null; projectId: string; fileId: string }) {
  const owner = draftKey(projectId, fileId, sessionId);
  const handoff = useComposerDraft((s) => !!s.drafts[owner]?.handoff);
  const continueList = useEditor((s) => s.continueList);
  const detail = useSession(projectId, sessionId);
  const list = useSessions(projectId);
  const live = useLiveRuns();
  const summary = list.data?.find((s) => s.id === sessionId);
  const info = summary ?? detail.data ?? null;
  const queue = (summary ?? info)?.queuedDirection;
  // A restarted request must show the original model and scope from the
  // same snapshot as the revision submitted to the server for approval.
  const changed = !!(queue?.issue && detail.data && detail.data.queuedDirection?.revision !== queue.revision);
  const refresh = detail.refetch;
  useEffect(() => {
    if (changed) void refresh();
  }, [changed, queue?.revision, refresh]);
  const first = queue && !changed
    ? (!queue.issue ? live.get(queue.afterRunId)?.info : null) ?? detail.data?.runs.find((r) => r.runId === queue.afterRunId)
    : undefined;

  const items = useMemo(() => sessionItems(detail.data?.runs ?? [], live, sessionId, detail.hasNextPage),
    [detail.data, detail.hasNextPage, live, sessionId]);
  const busyRun = items.map((i) => i.live).find((r) => r?.info.status === "running") ?? null;
  // A fork contains read-only history. Its original plan stays with the source session.
  const research = items.findLast((i) => {
    const run = i.live?.info ?? i.run!;
    return run.skill === RESEARCH_SKILL && run.sessionId === sessionId;
  });
  const fork = useForkSession();
  const onFork = (runId: string) => {
    if (!sessionId || fork.isPending) return;
    fork.mutate(
      { projectId, id: sessionId, runId },
      {
        onSuccess: (s) => {
          useEditor.getState().openSession(s.id);
          say({ tone: "done", text: `Forked into “${s.name}”. The original is unchanged.` });
        },
      },
    );
  };
  const lastHistory = sessionId ? items.findLastIndex((i) => (i.live?.info ?? i.run!).sessionId !== sessionId) : -1;
  const source = info?.forkOf ? list.data?.find((s) => s.id === info.forkOf!.sessionId) : undefined;
  const events = items.at(-1)?.live?.events;
  const latest = events?.at(-1);
  const lastEvents = `${events?.length ?? 0}:${latest?.kind === "text" ? latest.text.length : 0}`;
  const bottom = useStickToBottom(`${items.length}:${lastEvents}:${items.at(-1)?.live?.info.status}`);

  return (
    <RuntimeHistory value={!summary && detail.data ? [detail.data] : list.data ?? []}>
    <div className="sess-view" role="region" aria-label={info ? `Session · ${info.name}` : "New session"}>
      <SessionHeader session={info} projectId={projectId} fileId={fileId} onFork={sessionId ? () => {
        const last = [...items].reverse().find((i) => {
          const r = i.live?.info ?? i.run!;
          return r.sessionId === sessionId && !isActiveRun(r.status);
        });
        if (last) onFork(last.id);
      } : undefined} canFork={items.some((i) => {
        const r = i.live?.info ?? i.run!;
        return r.sessionId === sessionId && !isActiveRun(r.status);
      })} onExport={info && items.length ? async () => {
        const doc = docSnapshot().doc;
        try {
          const all = detail.hasNextPage ? sessionItems((await api.getSession(projectId, info.id)).runs, live, info.id, false) : items;
          const runs = all.map((i) => transcriptRun(i.run, i.live));
          downloadText(transcriptFileName(info.name), transcriptMarkdown(info, runs, (id) => doc?.get(id)?.name ?? id), "text/markdown");
        } catch (err) {
          say({ tone: "failed", text: "Couldn’t export the transcript", detail: errorMessage(err) });
        }
      } : undefined} />
      <ScrollArea className="sess-msgs-wrap">
        <div className="sess-msgs" ref={bottom}>
          {sessionId && detail.isPending && items.length === 0 ? (
            <div className="sess-loading">
              <Spinner label="Loading the session" />
            </div>
          ) : sessionId && detail.isError && !detail.data ? (
            <p className="list-note" role="alert">Couldn't load this session: {errorMessage(detail.error)}</p>
          ) : items.length === 0 ? (
            // A-09: the empty state sits directly above the composer: one concrete example, and how to target.
            <div className="sess-empty">
              <p className="msg__agent"><span className="pixel-companion" aria-hidden />What should change?</p>
              <p className="sess-empty__hint">Try “Make the primary button 52 px tall”. Type @ to point at a layer.</p>
            </div>
          ) : (
            <>
            {detail.isError && <p role="alert">{errorMessage(detail.error)}</p>}
            {detail.hasNextPage && (
              <Button size="sm" variant="ghost" disabled={detail.isFetching} onClick={() => void detail.fetchNextPage()}>
                Show earlier messages
              </Button>
            )}
            {!detail.hasNextPage && info?.continuedFrom ? <ContinuityLink dir="from" id={info.continuedFrom} /> : null}
            {items.map((i, n) => (
              <Fragment key={i.id}>
                <RunMessages latest={n === items.length - 1} busy={!!busyRun} projectId={projectId} run={i.run} live={i.live} fileId={fileId} sessionId={sessionId} onFork={onFork} />
                {n === lastHistory ? (
                  <div className="sess-fork-divider" role="separator">
                    <IconBranch />
                    <span className="u-truncate">
                      Forked from {source ? <button type="button" className="sess-fork-divider__link" onClick={() => useEditor.getState().openSession(source.id)}>“{source.name}”</button> : "another session"} · continues here
                    </span>
                  </div>
                ) : null}
              </Fragment>
            ))}
            {info?.continuedIn ? <ContinuityLink dir="in" id={info.continuedIn} /> : null}
            </>
          )}
        </div>
      </ScrollArea>
      {sessionId && research ? <ResearchPlanCard key={sessionId} projectId={projectId} fileId={fileId} sessionId={sessionId}
        run={research.live?.info ?? research.run!} steps={transcriptSteps(research.run?.steps, research.live?.events)} /> : null}
      {/* A-09: an outstanding question or permission takes the composer region, not the history. */}
      <SessionRequests fileId={fileId} sessionId={sessionId} />
      <ContextSuggestion sessionId={sessionId} context={info?.context} onContinue={() => info && continueInNewSession(info)} />
      {/* The continue list only offers a start elsewhere before this conversation has one. */}
      {handoff && !sessionId ? <HandoffCard /> : continueList && items.length === 0 ? <ContinueList fileId={fileId} /> : null}
      {queue && sessionId && <DirectionQueue key={queue.revision} queue={queue} projectId={projectId} fileId={fileId}
        sessionId={sessionId} first={first} />}
      <Composer key={owner} projectId={projectId} fileId={fileId} sessionId={sessionId} queued={!!queue} busyRun={busyRun} placeholder={handoff ? "What should the new session do first?" : sessionId ? "Follow up, or type / for skills…" : "Ask anything, or type / for skills…"} />
    </div>
    </RuntimeHistory>
  );
}

function NewSession() {
  return (
    <>
      <Menu>
        <MenuTrigger asChild>
          <IconButton label="New" icon={<IconPlus />} />
        </MenuTrigger>
        <MenuContent align="end">
          <MenuItem icon={<IconNewSession />} shortcut="Alt+N" onSelect={startNewSession}>New session</MenuItem>
          <MenuItem icon={<IconResearch />} onSelect={() => openResearchForm()}>Research…</MenuItem>
        </MenuContent>
      </Menu>
    </>
  );
}

export function SessionsSection() {
  const fileId = useParams("fileId");
  const projectId = useEditor((s) => s.projectId) ?? undefined;
  const activeId = useEditor((s) => s.activeSessionId);
  const open = useEditor((s) => s.sessionOpen);
  const researching = useResearchForm((s) => s.question !== null);
  if (researching) return <ResearchForm fileId={fileId} />;
  return (
    <>
      {!open && <PanelHeader title="Sessions" actions={<><NewSession /><CloseChat /></>} />}
      <AiStatusNote />
      {open && projectId ? (
        <SessionView key={activeId ?? "new"} sessionId={activeId} projectId={projectId} fileId={fileId} />
      ) : (
        <ScrollArea>
          <SessionList projectId={projectId} />
        </ScrollArea>
      )}
    </>
  );
}
