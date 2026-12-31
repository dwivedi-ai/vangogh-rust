import { Link, useNavigate } from "../navigation";
import { Button, EmptyState, Menu, MenuContent, MenuItem, MenuLabel, MenuTrigger, Select, Skeleton } from "@vangogh/ui";
import { IconActivity, IconAlert, IconArrowUpRight, IconCheck, IconChevronDown, IconChevronRight, IconClose, IconComment, IconDownload, IconEllipse, IconHistory, IconJson, IconLayers, IconRectangle, IconSessions, IconTable, IconUndo } from "@vangogh/ui/icons";
import { useMemo, useState, type ReactNode } from "react";
import type { ActivityItem } from "../api";
import { errorMessage, useActivity, useProjects, useRunRecord, useRunVersion } from "../api/queries";
import { NativeReceipt } from "./NativeReceipt";
import { CollectionEmpty, LinkButton } from "./CollectionEmpty";
import { stoppedNote } from "../lib/sessions";
import { providerName } from "../state/app";
import { plural } from "../lib/text";
import { downloadText } from "../lib/download";
import { durationBetween, relativeTime } from "../lib/time";

/*
 * Activity (docs/15 § 5, docs/16 § Run tracking): AI runs and comment threads, newest first,
 * grouped by day. A run opens to its steps and "what the AI saw"; applied runs can be undone
 * (in the file, as one step). Export JSON or CSV of what's listed.
 */

type Filter = "all" | "runs" | "comments";
type RunItem = Extract<ActivityItem, { kind: "run" }>;

// The outcome as an icon and text in its semantic colour, not a filled badge (Q-01 711:1).
const STATUS: Record<RunItem["run"]["status"], { label: string; tone: "success" | "neutral" | "danger" | "review" | "ai"; icon: ReactNode }> = {
  applied: { label: "Applied", tone: "success", icon: <IconCheck /> },
  awaitingReview: { label: "To review", tone: "review", icon: <IconLayers /> },
  running: { label: "Running", tone: "ai", icon: <IconEllipse /> },
  completed: { label: "Answered", tone: "neutral", icon: <IconComment /> },
  rejected: { label: "Rejected", tone: "neutral", icon: <IconClose /> },
  cancelled: { label: "Stopped", tone: "neutral", icon: <IconRectangle /> },
  failed: { label: "Failed", tone: "danger", icon: <IconAlert /> },
  reverted: { label: "Undone", tone: "neutral", icon: <IconUndo /> },
};

function dayLabel(iso: string, now = new Date()): string {
  const d = new Date(iso);
  const start = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((start(now) - start(d)) / 86_400_000);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  return d.toLocaleDateString(undefined, { weekday: days < 7 ? "long" : undefined, month: "short", day: "numeric", year: d.getFullYear() === now.getFullYear() ? undefined : "numeric" });
}

const duration = (r: RunItem["run"]) => durationBetween(r.createdAt, r.finishedAt);
const csvCell = (v: unknown) => {
  const s = v === null || v === undefined ? "" : String(v);
  return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
};

/** CSV of activity items (one row each). */
export function activityCsv(items: readonly ActivityItem[]): string {
  const head = ["kind", "at", "project", "file", "status", "prompt_or_comment", "summary", "model", "input_tokens", "output_tokens", "author", "provider", "requested_model", "reasoning_effort"];
  const rows = items.map((i) =>
    i.kind === "run"
      ? ["run", i.at, i.projectName, i.fileName ?? "", i.run.status, i.run.prompt, i.run.summary ?? "", i.run.model, i.run.usage.inputTokens, i.run.usage.outputTokens, "", i.run.provider, i.run.requestedModel, i.run.effort]
      : ["comment", i.at, i.projectName, i.fileName ?? "", i.resolved ? "resolved" : "open", i.body, "", "", "", "", i.author, "", "", ""],
  );
  return [head, ...rows].map((r) => r.map(csvCell).join(",")).join("\n") + "\n";
}

/** Provider, duration, tokens, model and effort: details of the run, shown when it is opened. */
function runFacts(r: RunItem["run"]): string[] {
  const tokens = r.usage.inputTokens + r.usage.outputTokens;
  return [providerName(r.provider), duration(r), tokens ? `${(tokens / 1000).toFixed(1)}k tokens` : null, r.model, r.effort].filter((x): x is string => !!x);
}

function RunDetails({ item }: { item: RunItem }) {
  const rec = useRunRecord(item.fileId, item.id, true);
  const [saw, setSaw] = useState(false);
  if (rec.isPending) return <Skeleton width="60%" height="var(--ui-size-10)" />;
  if (rec.isError) return <p className="act-detail__note">{errorMessage(rec.error)}</p>;
  const r = rec.data;
  return (
    <div className="act-detail">
      {item.run.summary ? <p className="act-row__sum">{item.run.summary}</p> : null}
      {runFacts(item.run).length || r.run.inputRevision != null ? <p className="act-detail__note act-row__parts">
        {runFacts(item.run).map((f) => <span key={f}>{f}</span>)}
        {r.run.inputRevision != null ? <span>Started at revision {r.run.inputRevision}</span> : null}
      </p> : null}
      {r.run.warnings?.map((warning, i) => <p role="status" key={i}>{warning}</p>)}
      <NativeReceipt projectId={r.run.projectId} steps={r.steps} canvasUndo={r.canRevert && !!item.fileName} />
      {r.steps.length ? (
        <ol className="act-steps">
          {r.steps.map((s, i) => (
            <li key={i} data-ok={s.ok || undefined}>
              {s.ok ? <IconCheck aria-label="Done" /> : <IconClose aria-label="Failed" />}
              <span className="act-steps__tool">{s.native?.label ?? s.tool}</span>
              <span className="act-steps__sum u-truncate">{s.summary}</span>
            </li>
          ))}
        </ol>
      ) : (
        <p className="act-detail__note">No steps recorded.</p>
      )}
      {r.context ? (
        <div className="act-saw">
          <button type="button" className="act-saw__toggle" aria-expanded={saw} onClick={() => setSaw((o) => !o)}>
            <IconChevronRight data-open={saw || undefined} />
            What the AI saw
          </button>
          {saw ? <pre className="act-saw__body u-mono">{r.context}</pre> : null}
        </div>
      ) : null}
    </div>
  );
}

/** An applied run → the version its changes were saved in, shown in the file. */
function ShowVersion({ item }: { item: RunItem }) {
  const navigate = useNavigate();
  const version = useRunVersion(item.fileId, item.run).data;
  if (!version) return null;
  return (
    <Button variant="ghost" size="sm" icon={<IconHistory />} onClick={() => void navigate({ to: "/files/$fileId", params: { fileId: item.fileId }, search: { version: version.id } })}>
      Show version
    </Button>
  );
}

/**
 * One event (Q-04 847:1): a 20 px object mark (violet conversation for an AI run, the comment bubble for
 * a thread), what happened over where and when, the outcome in a 144 px track and a 32 px disclosure.
 * Inside a project the project name is already the page's heading, so the meta names only the file.
 */
function Row({ item, inProject }: { item: ActivityItem; inProject: boolean }) {
  const [open, setOpen] = useState(false);
  const navigate = useNavigate();
  const where = [inProject ? null : item.projectName, item.fileName ?? "Deleted file"].filter(Boolean).join(" / ");
  const meta = <span className="act-row__meta"><span>{where}</span><span>{relativeTime(item.at)}</span></span>;
  if (item.kind === "comment") {
    const inner = <>
      <IconComment className="act-row__mark" aria-hidden="true" />
      <span className="act-row__text">
        <span className="act-row__title u-truncate"><strong>{item.author}</strong> <span className="act-row__quote">“{item.body}”</span></span>
        {meta}
      </span>
      <span className="act-status act-row__outcome"><span className="act-row__parts">
        <span>{item.resolved ? "Resolved" : "Open"}</span>{item.replies ? <span>{plural(item.replies, "reply", "replies")}</span> : null}
      </span></span>
      <span className="act-row__chevron" aria-hidden="true">{item.fileName ? <IconChevronRight /> : null}</span>
    </>;
    return (
      <li className="act-row" data-kind="comment">
        {/* A thread goes straight to its file, where the comment lives. */}
        {item.fileName ? <Link to="/files/$fileId" params={{ fileId: item.fileId }} className="act-row__head">{inner}</Link>
          : <div className="act-row__head">{inner}</div>}
      </li>
    );
  }
  const st = STATUS[item.run.status];
  return (
    <li className="act-row" data-kind="run" data-open={open || undefined}>
      <button type="button" className="act-row__head" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        <IconSessions className="act-row__mark" data-tone="ai" aria-hidden="true" />
        <span className="act-row__text">
          <span className="act-row__title u-truncate">
            {item.run.skill ? <span className="msg__skill">/{item.run.skill} </span> : null}{item.run.prompt}
          </span>
          {meta}
        </span>
        <span className="act-status act-row__outcome" data-tone={st.tone}>
          {st.icon}
          {st.label}
        </span>
        <span className="act-row__chevron" aria-hidden="true">{open ? <IconChevronDown /> : <IconChevronRight />}</span>
      </button>
      {/* Errors stay visible at rest; the rest opens. */}
      {item.run.stoppedEarly ? (
        <p className="act-row__sum act-row__indent">{stoppedNote(item.run.stoppedEarly)}</p>
      ) : item.run.error ? (
        <p className="act-row__sum act-row__sum--error act-row__indent">{item.run.error}</p>
      ) : null}
      {open ? (
        <div className="act-row__more act-row__indent">
          <RunDetails item={item} />
          <div className="act-row__actions">
            {item.fileName ? (
              <Button variant="secondary" size="sm" icon={<IconArrowUpRight />}
                onClick={() => void navigate({ to: "/files/$fileId", params: { fileId: item.fileId }, search: item.run.sessionId ? { session: item.run.sessionId } : {} })}>
                Open in file
              </Button>
            ) : null}
            {item.fileName && item.run.status === "applied" ? <ShowVersion item={item} /> : null}
            {item.canRevert && item.fileName ? (
              <Button variant="ghost" size="sm" icon={<IconUndo />} onClick={() => void navigate({ to: "/files/$fileId", params: { fileId: item.fileId }, search: { revert: item.id } })}>
                Undo run
              </Button>
            ) : null}
          </div>
        </div>
      ) : null}
    </li>
  );
}

/** CSV or JSON of what is listed (the pages loaded so far), behind one Export button. */
function ExportMenu({ items, partial }: { items: readonly ActivityItem[]; partial: boolean }) {
  const stamp = new Date().toISOString().slice(0, 10);
  return (
    <Menu>
      <MenuTrigger asChild>
        <Button variant="secondary" size="sm" icon={<IconDownload />} iconRight={<IconChevronDown />}>
          Export
        </Button>
      </MenuTrigger>
      <MenuContent align="end">
        <MenuLabel>{partial ? `The ${plural(items.length, "item")} loaded so far` : plural(items.length, "item")}</MenuLabel>
        <MenuItem icon={<IconTable />} onSelect={() => downloadText(`activity-${stamp}.csv`, activityCsv(items), "text/csv")}>
          CSV
        </MenuItem>
        <MenuItem icon={<IconJson />} onSelect={() => downloadText(`activity-${stamp}.json`, JSON.stringify(items, null, 2), "application/json")}>
          JSON
        </MenuItem>
      </MenuContent>
    </Menu>
  );
}

/** Workspace Activity: narrow it to one project (the server filters). */
function ProjectFilter({ value, onChange }: { value: string; onChange: (id: string) => void }) {
  const projects = useProjects();
  if (!projects.data || projects.data.length < 2) return null;
  return (
    <Select<string>
      ariaLabel="Project"
      className="act__filter"
      value={value}
      onChange={onChange}
      options={[{ value: "", label: "All projects" }, ...projects.data.map((p) => ({ value: p.id, label: p.name }))]}
    />
  );
}

export function ActivityList({ projectId }: { projectId?: string }) {
  const [filter, setFilter] = useState<Filter>("all");
  const [project, setProject] = useState("");
  const scope = projectId ?? (project || undefined);
  const activity = useActivity({ projectId: scope, kind: filter === "all" ? undefined : filter === "runs" ? "run" : "comment" });
  const items = activity.data ?? [];
  const groups = useMemo(() => {
    const out: { day: string; items: ActivityItem[] }[] = [];
    for (const i of items) {
      const day = dayLabel(i.at);
      if (out.at(-1)?.day !== day) out.push({ day, items: [] });
      out.at(-1)!.items.push(i);
    }
    return out;
  }, [items]);
  return (
    <div className="act act--log">
      <div className="act__bar">
        {projectId ? null : <ProjectFilter value={project} onChange={setProject} />}
        <Select<Filter>
          ariaLabel="Show"
          className="act__filter"
          value={filter}
          onChange={setFilter}
          options={[
            { value: "all", label: "Everything" },
            { value: "runs", label: "AI runs" },
            { value: "comments", label: "Comments" },
          ]}
        />
        <span className="act__sp" />
        {items.length ? <ExportMenu items={items} partial={!!activity.hasNextPage} /> : null}
      </div>
      {activity.isPending ? (
        <ul className="act-list" aria-busy="true">
          {[0, 1, 2].map((i) => (
            <li key={i} className="act-row">
              <div className="act-row__body">
                <Skeleton width="50%" height="var(--ui-size-10)" />
                <Skeleton width="30%" height="var(--ui-size-8)" />
              </div>
            </li>
          ))}
        </ul>
      ) : activity.isError && !activity.data ? (
        <EmptyState icon={<IconActivity />} title="Couldn't load activity" description={errorMessage(activity.error)} action={<Button onClick={() => void activity.refetch()}>Try again</Button>} />
      ) : !items.length ? (
        filter !== "all" || project ? (
          // A narrowed list with nothing in it is not an empty workspace: say so and offer the way back.
          <div className="no-matches" role="status">
            <p>{filter === "comments" ? "No comments here yet." : filter === "runs" ? "No AI runs here yet." : "No activity in this project yet."}</p>
            <Button variant="secondary" onClick={() => { setFilter("all"); setProject(""); }}>Show all activity</Button>
          </div>
        ) : (
          <CollectionEmpty action={projectId ? undefined : <LinkButton to="/all-files">All files</LinkButton>}>Runs and changes will appear here.</CollectionEmpty>
        )
      ) : (
        groups.map((g) => (
          <section key={g.day} className="act-day" aria-label={g.day}>
            <h2 className="act-day__label">{g.day}</h2>
            <ul className="act-list">
              {g.items.map((i) => (
                <Row key={`${i.projectId}:${i.fileId}:${i.kind}:${i.id}`} item={i} inProject={!!projectId} />
              ))}
            </ul>
          </section>
        ))
      )}
      {activity.isFetchNextPageError && <p role="alert">{errorMessage(activity.error)}</p>}
      {activity.hasNextPage && (
        <Button disabled={activity.isFetching} onClick={() => void activity.fetchNextPage()}>
          {activity.isFetchingNextPage ? "Loading…" : activity.isFetchNextPageError ? "Try again" : "Load more"}
        </Button>
      )}
    </div>
  );
}
