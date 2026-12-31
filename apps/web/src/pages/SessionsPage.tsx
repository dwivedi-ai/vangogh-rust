import { Button, Input, Select } from "@vangogh/ui";
import { IconArrowRight, IconCheck, IconChevronDown, IconChevronLeft, IconChevronRight, IconFolder, IconLayers, IconSearch, IconSessions, IconFilter } from "@vangogh/ui/icons";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { useAllSessions, useProjects, useSession } from "../api/queries";
import type { ActiveSession } from "../api/types";
import { CollectionEmpty } from "../components/CollectionEmpty";
import { PageHeader } from "../components/AppLayout";
import { Foothills, useDecoded, useSessionFile, useSuggestionShot } from "../components/SessionArt";
import { plural } from "../lib/text";
import { relativeTime } from "../lib/time";
import { Link, useNavigate } from "../navigation";

type Status = "all" | "review" | "applied";
type Sort = "updated" | "oldest" | "name";
const PAGE = 6;
/** The list (≥ 480) and the detail (≥ 360) side by side, 32 apart, inside the page's padding. */
const NARROW = 960;

const inStatus = (s: ActiveSession, status: Status) =>
  status === "all" || (status === "review" ? s.state === "review" && s.pending > 0 : s.state === "applied");

/** The session's screen: its waiting suggestion's whole screen, else the file's own thumbnail. */
function useSessionShot(session: ActiveSession) {
  const suggestion = useSuggestionShot(session);
  const { file } = useSessionFile(session);
  const saved = useDecoded(suggestion ? null : file?.thumbnailUrl ?? null);
  return suggestion ?? saved;
}

/** Where the session stands, in words (22:90): waiting reviews in the primary colour, the rest quiet. */
function SessionState({ session }: { session: ActiveSession }) {
  if (session.state === "review" && session.pending > 0) {
    return <span className="session-row__state" data-tone="review"><span className="session-row__dot" aria-hidden="true" />{session.pending} to review</span>;
  }
  if (session.state === "applied") return <span className="session-row__state"><IconCheck aria-hidden="true" />Applied</span>;
  if (session.state === "running") return <span className="session-row__state" data-tone="ai">Working</span>;
  if (session.state === "failed") return <span className="session-row__state">Stopped</span>;
  return <span className="session-row__state">No changes</span>;
}

function SessionRow({ session, selected, onSelect }: { session: ActiveSession; selected: boolean; onSelect: () => void }) {
  const shot = useSessionShot(session);
  const { fileName } = useSessionFile(session);
  return (
    <button type="button" className="session-row" aria-pressed={selected} data-selected={selected || undefined} onClick={onSelect}>
      <span className="session-row__shot" data-shape={shot && shot.w > shot.h ? "landscape" : "portrait"}>
        {shot ? <img src={shot.src} alt="" /> : <IconLayers aria-hidden="true" />}
      </span>
      <span className="session-row__text">
        <span className="session-row__title u-truncate">{session.name}</span>
        <span className="session-row__time">{relativeTime(session.updatedAt)}</span>
        <span className="session-row__meta">
          {fileName ? <span className="u-truncate">{fileName}</span> : null}
          <SessionState session={session} />
        </span>
      </span>
    </button>
  );
}

const STARS = "M0 124H4V128H0ZM12 60H16V64H12ZM24 152H28V156H24ZM44 12H49V17H44ZM84 92H88V96H84ZM116 40H120V44H116ZM100 0H104V4H100ZM76 190H81V195H76ZM122 212H126V216H122ZM52 228H56V232H52ZM46 130H49V133H46ZM338 36H342V40H338ZM364 4H369V9H364ZM386 92H390V96H386ZM442 76H446V80H442ZM404 143H408V147H404ZM352 124H356V128H352ZM448 156H454V162H448ZM366 216H371V221H366ZM412 248H416V252H412ZM450 222H454V226H450ZM340 260H344V264H340ZM398 200H401V203H398ZM94 154H98V158H94Z";
const LIGHT = "M4 0H8V4H12V8H8V12H4V8H0V4H4ZM95 80H98V83H101V86H98V89H95V86H92V83H95ZM20 152H22V154H24V156H22V158H20V156H18V154H20ZM340 26H342V28H344V30H342V32H340V30H338V28H340ZM409 74H412V77H415V80H412V83H409V80H406V77H409ZM376 202H380V206H384V210H380V214H376V210H372V206H376Z";

/** The selected session (22:161): its screen in the night sky, then what it suggests and the way in. */
function SessionDetail({ session }: { session: ActiveSession }) {
  const shot = useSessionShot(session);
  const { fileId, fileName } = useSessionFile(session);
  const runs = useSession(session.projectId, session.id).data?.runs ?? [];
  const waiting = session.state === "review" && session.pending > 0;
  const listed = runs.filter(r => r.status === (waiting ? "awaitingReview" : "applied"));
  return (
    <aside className="session-detail" aria-label={session.name}>
      <div className="session-detail__preview">
        <svg className="session-detail__sky" viewBox="0 0 496 408" preserveAspectRatio="xMidYMax slice" aria-hidden="true" focusable="false">
          <path className="session-art__stars" d={STARS} transform="translate(22 26)" />
          <path className="session-art__light" d={LIGHT} transform="translate(44 58)" />
          <path className="session-art__far" d="M304 408V404H316V400H328V396H336V392H344V384H352V376H360V368H368V364H376V356H384V352H392V344H400V336H408V332H420V328H428V332H436V336H444V340H452V336H460V328H468V320H476V316H484V308H496V408Z" />
          <path className="foothills__starry" d="M340 408V404H356V400H364V396H372V388H380V384H388V376H396V372H404V364H416V360H428V364H436V372H444V376H452V372H460V364H468V356H476V352H488V348H496V408Z" />
          <path className="foothills__ink" d="M372 408V404H384V400H392V392H400V388H412V384H420V388H428V396H444V392H456V388H464V384H472V376H480V372H488V368H496V408Z" />
        </svg>
        <svg className="session-detail__hills" viewBox="0 0 96 88" width={144} height={132} aria-hidden="true" focusable="false">
          <Foothills />
        </svg>
        {shot ? <img className="session-detail__shot" src={shot.src} alt="" /> : null}
      </div>
      <div className="session-detail__body">
        <div className="session-detail__head">
          <h2 className="session-detail__title">{session.name}</h2>
          <p className="session-detail__where">
            <IconFolder aria-hidden="true" /><span className="u-truncate">{session.projectName}</span>
            {fileName ? <><IconChevronRight aria-hidden="true" /><span className="u-truncate">{fileName}</span></> : null}
          </p>
        </div>
        {listed.length ? (
          <div className="session-detail__changes">
            <h3>{waiting ? "Suggested changes" : "Applied changes"}</h3>
            <ul>
              {listed.map(r => <li key={r.runId}><IconLayers aria-hidden="true" /><span>{r.summary ?? r.prompt}</span></li>)}
            </ul>
          </div>
        ) : null}
        <div className="session-detail__actions">
          {waiting ? (
            <Link className="bui-btn session-detail__review" data-variant="primary" data-size="md" to="/files/$fileId" params={{ fileId }} search={{ session: session.id }}>
              {"Review " + plural(session.pending, "suggestion")}<IconArrowRight aria-hidden="true" />
            </Link>
          ) : null}
          <Link className="bui-btn" data-variant="secondary" data-size="md" to="/files/$fileId" params={{ fileId }} search={{ session: session.id }}>
            <IconSessions aria-hidden="true" />Open chat
          </Link>
        </div>
      </div>
    </aside>
  );
}

/**
 * All sessions (22:1, 22:164): every AI session in the workspace, searchable, narrowed by project and
 * state, grouped by project six to a page; the selected one shows its screen and the way back in.
 */
export function SessionsPage() {
  const sessions = useAllSessions();
  const projects = useProjects().data ?? [];
  const [q, setQ] = useState("");
  const [project, setProject] = useState("");
  const [status, setStatus] = useState<Status>("all");
  const [sort, setSort] = useState<Sort>("updated");
  const [page, setPage] = useState(0);
  const [picked, setPicked] = useState<string | null>(null);
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  // Below two columns' width the detail has no room: a row opens its session instead (until 1024/390 are drawn).
  const ref = useRef<HTMLDivElement>(null);
  const [narrow, setNarrow] = useState(false);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setNarrow(el.clientWidth < NARROW));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const navigate = useNavigate();
  const open = (s: ActiveSession) => navigate({ to: "/files/$fileId", params: { fileId: s.fileIds.at(-1)! }, search: { session: s.id } });

  const usable = useMemo(() => (sessions.data ?? []).filter(s => s.fileIds.length), [sessions.data]);
  const scoped = useMemo(() => {
    const needle = q.trim().toLowerCase();
    return usable.filter(s => (!project || s.projectId === project) && (!needle || `${s.name} ${s.projectName}`.toLowerCase().includes(needle)));
  }, [usable, q, project]);
  const counts = { all: scoped.length, review: scoped.filter(s => inStatus(s, "review")).length, applied: scoped.filter(s => inStatus(s, "applied")).length };
  const list = useMemo(() => {
    const out = scoped.filter(s => inStatus(s, status));
    if (sort === "name") return out.sort((a, b) => a.name.localeCompare(b.name));
    return out.sort((a, b) => sort === "oldest" ? a.updatedAt.localeCompare(b.updatedAt) : b.updatedAt.localeCompare(a.updatedAt));
  }, [scoped, status, sort]);
  const pages = Math.max(1, Math.ceil(list.length / PAGE));
  const at = Math.min(page, pages - 1);
  const shown = list.slice(at * PAGE, at * PAGE + PAGE);
  const groups: { id: string; name: string; items: ActiveSession[] }[] = [];
  for (const s of shown) {
    const g = groups.find(x => x.id === s.projectId);
    if (g) g.items.push(s);
    else groups.push({ id: s.projectId, name: s.projectName, items: [s] });
  }
  const selected = shown.find(s => s.id === picked) ?? shown[0] ?? null;
  const toggle = (id: string) => setClosed(c => { const n = new Set(c); if (n.has(id)) n.delete(id); else n.add(id); return n; });
  const restart = () => setPage(0);

  return (
    <div ref={ref} className="page sessions-page" data-narrow={narrow || undefined}>
      <PageHeader title="All sessions">
        <div className="sessions-page__tools">
          <Input type="search" icon={<IconSearch />} aria-label="Search sessions" placeholder="Search sessions" value={q}
            onChange={(e) => { setQ(e.target.value); restart(); }} wrapperClassName="sessions-page__search" />
          {projects.length > 1 ? (
            <Select<string> ariaLabel="Project" className="sessions-page__project" leading={<IconFolder />} value={project} onChange={(v) => { setProject(v); restart(); }}
              options={[{ value: "", label: "All projects" }, ...projects.map(p => ({ value: p.id, label: p.name }))]} />
          ) : null}
        </div>
      </PageHeader>
      {sessions.isSuccess && usable.length === 0 ? (
        <CollectionEmpty>Conversations with the AI appear here.</CollectionEmpty>
      ) : (
        <div className="sessions-page__browser">
          <div className="sessions-page__list">
            <div className="sessions-page__filters">
              <div className="sessions-page__status" role="group" aria-label="Show">
                {(["all", "review", "applied"] as const).map(s => (
                  <button key={s} type="button" className="sessions-page__tab" aria-pressed={status === s} onClick={() => { setStatus(s); restart(); }}>
                    <span>{s === "all" ? "All" : s === "review" ? "Ready for review" : "Applied"}</span>
                    <span className="sessions-page__tab-count">{counts[s]}</span>
                  </button>
                ))}
              </div>
              <Select<Sort> ariaLabel="Sort" variant="ghost" className="sessions-page__sort" leading={<IconFilter />} value={sort} onChange={setSort}
                options={[{ value: "updated", label: "Last updated" }, { value: "oldest", label: "Oldest first" }, { value: "name", label: "Name" }]} />
            </div>
            {list.length === 0 && sessions.isSuccess ? (
              <p className="sessions-page__none">No sessions match.</p>
            ) : (
              <div className="sessions-page__groups">
                {groups.map(g => (
                  <section key={g.id} className="session-group" aria-label={g.name}>
                    <button type="button" className="session-group__head" aria-expanded={!closed.has(g.id)} onClick={() => toggle(g.id)}>
                      <IconFolder aria-hidden="true" /><span className="session-group__name u-truncate">{g.name}</span>
                      <span className="session-group__rule" aria-hidden="true" />
                      <IconChevronDown className="session-group__chevron" aria-hidden="true" />
                    </button>
                    {closed.has(g.id) ? null : g.items.map(s => (
                      <SessionRow key={s.id} session={s} selected={!narrow && s.id === selected?.id} onSelect={() => narrow ? open(s) : setPicked(s.id)} />
                    ))}
                  </section>
                ))}
              </div>
            )}
            {list.length ? (
              <div className="sessions-page__pager">
                <span>{`${at * PAGE + 1}–${Math.min(list.length, at * PAGE + PAGE)} of ${plural(list.length, "session")}`}</span>
                <Button variant="secondary" icon={<IconChevronLeft />} aria-label="Previous sessions" disabled={at === 0} onClick={() => setPage(at - 1)} />
                <Button variant="secondary" icon={<IconChevronRight />} aria-label="Next sessions" disabled={at >= pages - 1} onClick={() => setPage(at + 1)} />
              </div>
            ) : null}
          </div>
          {selected && !narrow ? <SessionDetail key={selected.id} session={selected} /> : null}
        </div>
      )}
    </div>
  );
}
