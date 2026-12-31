import { agentName, profile } from "../../adapters";
import type { NodeId, Op, RunState } from "@vangogh/engine";
import { Button, EmptyState, IconButton, ScrollArea } from "@vangogh/ui";
import { IconCheck, IconChevronRight, IconClose, IconPermission, IconReview, IconScope, IconWarning } from "@vangogh/ui/icons";
import { useEffect, useMemo, useRef, useState } from "react";
import { useSessions } from "../../api/queries";
import { HoldButton } from "../../components/HoldButton";
import { plural } from "../../lib/text";
import { BeforeAfter, holdHint } from "../ai/AiControls";
import { acceptRun, rejectRun, retryRequest } from "../ai/runs";
import { WorkSummary } from "../ai/WorkSummary";
import { RetryAction } from "../ai/RetryAction";
import { changeCount, describeChanges, safeAcceptance, safeCount } from "./changes";
import { RunPicker } from "./RunPicker";
import { LayerRow } from "./ReviewRows";
import { useReviewConflicts } from "./conflicts";
import { activeSession, useActivity, useDoc } from "../doc/useFileSync";
import { useDecided, usePendingRuns, useReviewRun } from "./useReview";
import { VerificationLine, verificationClean } from "./VerificationLine";
import { useEditor } from "../store";

/*
 * The Review panel (Atelier R-02, docs/16 § Review & suggestions): one suggestion at a time, read
 * in order: what was suggested, what the canvas shows (Before / After), what changes (layers with
 * current → suggested values, each decided in place), then Reject all / Accept all for the whole
 * suggestion. Several waiting suggestions share one picker in the header.
 * Decision Kit (S4.2): focus lands on the first change, never an answer; deletions a gate holds,
 * one by one or all together, are accepted by holding; conflicts answer with Keep mine.
 */

// Each layer can include several property rows. Large drafts can add thousands of layers.
// Keep the initial render small; decisions always cover the whole remaining run.
const LAYERS_PER_PAGE = 40;

function ReplaceScope({ run }: { run: RunState }) {
  const original = run.info.sessionId!;
  const session = useEditor((s) => s.activeSessionId);
  const busy = useActivity((s) => [...s.runs.values()].some((r) => r.info.sessionId === original && r.info.status === "running"));
  const file = activeSession()?.fileId;
  if (!file) return null;
  return original === session ? <RetryAction info={run.info} fileId={file} busy={busy} /> :
    <Button variant="secondary" size="sm" onClick={() => useEditor.getState().openSession(original)}>
      Open original session to retry on selection
    </Button>;
}

/** Who made it and from what, behind one quiet disclosure; a clean check folds in here too. */
function Provenance({ run, sessionName, clean }: { run: RunState; sessionName: string | null; clean: boolean }) {
  const info = run.info;
  const outside = info.provider === "external";
  const who = [info.provider && agentName(info), outside || profile(info.provider)?.scripted ? null : info.model].filter(Boolean).join(" · ") || "AI";
  return (
    <details className="rv-prov">
      <summary>
        <span className="pixel-companion" aria-hidden="true" />
        <span className="u-truncate">{who}</span>
        <IconChevronRight className="rv-prov__chevron" aria-hidden="true" />
      </summary>
      <div className="rv-prov__body">
        <p className="rv-prov__prompt">{info.prompt}</p>
        {sessionName ? <p>Session · {sessionName}</p> : null}
        {clean ? <VerificationLine verification={info.verification} runId={info.runId} /> : null}
      </div>
    </details>
  );
}

function ProposalChanges({ run, ops }: { run: RunState; ops: readonly Op[] }) {
  const doc = useDoc((s) => s.doc);
  const version = useDoc((s) => s.version); // before values and conflicts follow live edits
  const check = useReviewConflicts(run);
  const waiting = check.checking || !!check.issue;
  const changes = useMemo(() => (doc ? describeChanges(doc, ops, run.base, check.report, run.ops) : []), [doc, ops, run.ops, run.base, version, check.report]); // `version`: the mirror updates in place
  const [visible, setVisible] = useState(LAYERS_PER_PAGE);
  // The open change: the first one until you pick another (or close it); when it is decided,
  // the next one opens.
  const [chosen, setChosen] = useState<NodeId | null | undefined>(undefined);
  const open = chosen === null ? null : changes.some((c) => c.id === chosen) ? chosen : changes[0]?.id;
  const list = useRef<HTMLDivElement>(null);
  const reviewComponent = (main: NodeId) => {
    const index = changes.findIndex((c) => c.id === main);
    if (index < 0) return;
    setVisible((n) => Math.max(n, index + 1));
    setChosen(main);
    requestAnimationFrame(() => list.current?.children[index]?.querySelector("button")?.focus());
  };
  const count = changeCount(changes);
  const conflicts = changes.reduce((n, c) => n + (c.blocked || c.blockedDeletion ? 1 : c.props.filter((p) => p.conflict).length), 0);
  const safe = conflicts ? safeCount(changes) : count;
  const scope = run.info.scope ?? [];
  const missing = scope.some((id) => !doc?.get(id)) && changes.some((c) => c.blocked && !doc?.get(c.id));
  const gate = run.info.gate;
  const id = run.info.runId;
  const clean = verificationClean(run.info.verification);
  const none = waiting || (!!conflicts && safeAcceptance(changes, null)?.length === 0);
  const acceptLabel = conflicts ? `Accept other ${safe}` : null;
  // C-02 899:1: when every change conflicts there is nothing left to accept in bulk — no Accept (held or not)
  // and no zero count; Keep mine sits by each layer and Reject all answers the suggestion.
  const nothingSafe = !!conflicts && safe === 0;
  const stale = changes.filter((c) => c.blocked || c.blockedDeletion || c.props.some((p) => p.conflict));
  const staleWho = stale.length === 1 ? stale[0]!.name : stale.length === 2 ? "Both layers" : `${stale.length} layers`;
  return (
    <>
      {gate ? (
        <div className="rv-note" data-tone="attention">
          <IconPermission aria-hidden="true" />
          <p className="rv-run__gate"><strong>{gate}</strong>{changes.some(c => c.kind === "removed" || c.kind === "replaced") ? " Choose Before to see what would go." : null}</p>
        </div>
      ) : null}
      {conflicts ? (
        <div className="rv-note" data-tone="attention">
          <IconWarning aria-hidden="true" />
          {/* One line naming what changed (C-02 899:1); the other answers stay on the layers. */}
          <p className="rv-run__conflicts"><strong>{staleWho} {stale.length === 1 ? "has" : "have"} newer edits.</strong></p>
        </div>
      ) : null}
      {check.issue && <div className="rv-note" data-tone="attention">
        <IconWarning aria-hidden="true" />
        <div>
          <p role="alert" className="rv-run__conflicts">Couldn’t check the latest edits. {check.issue}</p>
          <Button size="sm" variant="secondary" disabled={check.checking} onClick={() => void check.retry()}>Check again</Button>
        </div>
      </div>}
      {missing && retryRequest(run.info, true) && <ReplaceScope run={run} />}
      <div className="rv-count">
        <strong>{plural(count, "change")}</strong>
        <span className="rv-count__state">
          {check.report?.recovered && "Recovered suggestion"}
          {check.report?.recovered && check.report?.acceptedSome && " · "}
          {check.report?.acceptedSome && "Partially accepted"}
        </span>
        {scope.length > 0 && <span className="rv-scope" title={scope.map((layer) => doc?.get(layer)?.name ?? `Removed (${layer})`).join(", ")}>
          <IconScope aria-hidden="true" /><span className="u-sr-only">Scope · </span>
          <span className="rv-scope__names">
            {scope.slice(0, 2).map((layer) => doc?.get(layer)?.name ?? "Removed layer").join(", ")}
            {scope.length > 2 && ` +${scope.length - 2}`}
          </span>
        </span>}
      </div>
      {check.report?.inputIndices && <p className="rv-run__meta">The preview also shows generated layout and instance updates.</p>}
      <WorkSummary info={run.info} nameOf={id => changes.find(c => c.id === id)?.name || doc?.get(id)?.name || id} />
      {clean ? null : <VerificationLine verification={run.info.verification} runId={id} />}
      <div ref={list} className="rv-run__changes">
        {changes.slice(0, visible).map((c, i) => (
          <LayerRow key={c.id} runId={id} gate={gate} change={c} live={c.kind !== "added" && !!doc?.get(c.id)} first={i === 0}
            open={open === c.id} reviewComponent={reviewComponent} onToggle={() => setChosen(open === c.id ? null : c.id)} waiting={waiting} />
        ))}
      </div>
      {visible < changes.length ? (
        <Button variant="ghost" size="sm" onClick={() => setVisible((n) => n + LAYERS_PER_PAGE)}>
          Show more layers ({visible} of {changes.length})
        </Button>
      ) : null}
      {/* C-01 777:120: bulk answers only when there is more than one change to decide; a single change's own
          Reject and Accept are the whole decision, so they are not repeated here. */}
      {changes.length > 1 ? <footer className="rv-run__foot" aria-label="All changes in this suggestion" data-single={nothingSafe || undefined}>
        <Button variant="secondary" icon={<IconClose />} onClick={() => rejectRun(id, count)}>
          Reject all
        </Button>
        {/* The open change owns the primary answer; the bulk one stays secondary. A gated
            suggestion's deletions are accepted together only by holding. */}
        {nothingSafe ? null : gate ? (
          <HoldButton size="md" label={acceptLabel ? `Hold to accept other ${safe}` : `Hold to accept all ${count}`} disabled={none}
            onConfirm={() => acceptRun(id, count)} onEarlyRelease={(k) => holdHint(k, gate)}>
            {acceptLabel ? `Hold to accept other ${safe}` : `Hold to accept all ${count}`}
          </HoldButton>
        ) : (
          <Button variant="secondary" icon={<IconCheck />} disabled={none} onClick={() => acceptRun(id, count)}>
            {acceptLabel ?? <><span>Accept all</span>{count > 1 && <span aria-hidden="true"> {count}</span>}</>}
          </Button>
        )}
      </footer> : null}
    </>
  );
}

function RunCard({ run, ops, sessionName, reviewing }: { run: RunState; ops: readonly Op[]; sessionName: string | null; reviewing: boolean }) {
  const id = run.info.runId;
  const title = run.info.summary ?? run.info.prompt;
  return (
    <section className="rv-run" data-reviewing={reviewing || undefined} aria-label={title}>
      <div className="rv-summary">
        <h3 className="rv-summary__title">{title}</h3>
        <Provenance run={run} sessionName={sessionName} clean={verificationClean(run.info.verification)} />
      </div>
      {reviewing && run.preview ? (
        <div className="rv-section">
          {run.preview.error ? <>
            <p className="rv-run__conflicts" role="alert">{run.preview.error}</p>
            <Button size="sm" variant="secondary" onClick={() => activeSession()?.loadPreview(id)}>Retry preview</Button>
          </> : <p role="status" className="rv-run__meta">Loading preview…</p>}
        </div>
      ) : <>
        {reviewing && (
          <div className="rv-compare">
            <span>On canvas</span>
            <BeforeAfter />
          </div>
        )}
        <ProposalChanges run={run} ops={ops} />
      </>}
    </section>
  );
}

export function ReviewPanel() {
  const close = () => useEditor.getState().setReviewPanel(false);
  const projectId = useEditor((s) => s.projectId);
  const sessions = useSessions(projectId ?? undefined);
  const decided = useDecided();
  const selected = useReviewRun(decided.settled);
  // Decisions in their commit window show at once: what they decided leaves the list.
  const runs = usePendingRuns();
  const run = selected && runs.includes(selected) ? selected : runs[0];
  const nameOf = (id: string | null) => (id ? (sessions.data?.find((x) => x.id === id)?.name ?? null) : null);
  // Focus lands on the change, never on an answer (xo-swim): the first change when the panel opens.
  const ref = useRef<HTMLElement>(null);
  const focused = useRef(false);
  useEffect(() => {
    if (focused.current || !run || selected?.preview) return;
    const at = ref.current?.querySelector<HTMLElement>("[data-first-change]");
    if (at) {
      focused.current = true;
      at.focus();
    }
  }, [run, selected]);
  return (
    <aside ref={ref} className="right-panel review-panel" aria-label="Review AI suggestions">
      <header className="rv-head">
        <IconReview className="rv-head__icon" aria-hidden="true" />
        <h2 className="rv-head__title">Review</h2>
        {runs.length > 1 && run ? <RunPicker runs={runs} selected={run.info.runId} /> : null}
        <IconButton label="Close review" icon={<IconClose />} onClick={close} />
      </header>
      <ScrollArea className="right-panel__scroll">
        {run ? (
          <RunCard key={run.info.runId} run={run} ops={decided.rest(run)} sessionName={nameOf(run.info.sessionId)} reviewing={run === selected} />
        ) : (
          <EmptyState icon={<IconCheck />} title="Nothing to review" description="AI suggestions on this file show up here, change by change, until you accept or reject them." />
        )}
      </ScrollArea>
    </aside>
  );
}
