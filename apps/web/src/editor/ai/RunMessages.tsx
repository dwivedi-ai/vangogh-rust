import { agentName, profile } from "../../adapters";
import { isActiveRun, type NativeAction, type NodeId, type RunInfo, type RunState } from "@vangogh/engine";
import { Tooltip } from "@vangogh/ui";
import { IconBranch, IconCheck, IconChevronDown, IconChevronRight, IconClose, IconError, IconFiles, IconRectangle, IconReview, IconScope, IconUndo, IconWaiting, IconWarning } from "@vangogh/ui/icons";
import { useCallback, useMemo, useState, type ReactNode } from "react";
import { RememberAnswer } from "./RememberAnswer";
import { useFile } from "../../api/queries";
import { type SessionRun } from "../../api/types";
import { durationBetween } from "../../lib/time";
import { continuing, retryRequest, revertRun, toolLabel } from "./runs";
import { type DocSnapshot } from "../doc/session";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { stagedNames, transcriptRun, unmadeSteps } from "./transcript";
import { RetryAction } from "./RetryAction";
import { RunProgress } from "./RunProgress";
import { NativeReceipt } from "../../components/NativeReceipt";
import { useEditor } from "../store";
import { WorkSummary } from "./WorkSummary";
import { ReviewCard } from "../review/ReviewCard";
import { VerificationLine, verificationClean } from "../review/VerificationLine";
import { detailsLabel, operationDetail, operationLabel, runPresentation } from "./runView";
import { RunVersionLink } from "../versions/VersionsPanel";
import { ChatText } from "./ChatText";
import { stoppedAppliedNote } from "../../lib/sessions";

/* ---------- Transcript ---------- */

/** The request's scope, under it (A-09b "Sent scope"): the cyan scope glyph, then what it covered.
 * A named layer selects on click and highlights on hover or focus. */
function SentScope({ scope }: { scope: readonly NodeId[] }) {
  const names = useDoc(
    useCallback((s: DocSnapshot) => scope.map((id) => (s.doc?.get(id) ? { id, name: s.doc.get(id)!.name } : { id, name: id, gone: true })), [scope]),
    (a, b) => a.length === b.length && a.every((x, i) => x.id === b[i]!.id && x.name === b[i]!.name && ("gone" in x) === ("gone" in b[i]!)),
  );
  const { select, setAiHighlight } = useEditor.getState();
  return (
    <div className="msg__scope">
      <IconScope aria-hidden="true" />
      {scope.length === 0 ? <span>Whole file</span> : names.map((n, i) => (
        <span key={n.id}>
          <button
            type="button"
            className="msg__scope-layer"
            disabled={"gone" in n}
            onClick={() => select([n.id])}
            onMouseEnter={() => setAiHighlight([n.id])}
            onMouseLeave={() => setAiHighlight([])}
            onFocus={() => setAiHighlight([n.id])}
            onBlur={() => setAiHighlight([])}
            title={"gone" in n ? "This layer no longer exists" : `Select “${n.name}”`}
          >
            {n.name}
          </button>
          {i < names.length - 1 ? <span aria-hidden="true">,</span> : null}
        </span>
      ))}
    </div>
  );
}

type StepView = { tool: string; native?: NativeAction; ok: boolean; summary: string; changed: readonly NodeId[] };
/** One operation in words (A-09b): 13/16 Interface, a 16 px glyph, never monospace. A failure
 * keeps its diagnostic under it; the raw tool name and summary stay in the tooltip. */
function Step({ st, review }: { st: StepView; review: boolean }) {
  const setAiHighlight = useEditor((s) => s.setAiHighlight);
  const highlight = st.changed.length ? {
    tabIndex: 0,
    "data-highlight": true,
    onMouseEnter: () => setAiHighlight(st.changed),
    onMouseLeave: () => setAiHighlight([]),
    onFocus: () => setAiHighlight(st.changed),
    onBlur: () => setAiHighlight([]),
  } : {};
  const detail = st.ok ? null : operationDetail(st.summary);
  const Icon = st.ok ? IconCheck : IconError;
  return (
    <div className="step" data-state={st.ok ? "done" : "error"} title={`${st.native?.label ?? toolLabel(st.tool)} · ${st.summary}`} {...highlight}>
      <Icon aria-hidden="true" />
      <span className="step__text">
        <span className="step__tool">{st.native?.label ?? operationLabel(st.tool, review && st.ok)}{st.ok ? "" : " failed"}</span>
        {detail ? <span className="step__sum">{detail}</span> : null}
      </span>
    </div>
  );
}

// A stable ref reveals the details once when opened, never on incoming events.
const revealDetails = (el: HTMLDivElement | null) => el?.scrollIntoView?.({ block: "nearest" });

/** The run's evidence behind one quiet disclosure (A-09b): operations first, then provenance and
 * the occasional actions. Same family as the verification disclosure: 24 px, chevron, 13/16. */
function RunDetails({ label, open, setOpen, children }: { label: ReactNode; open: boolean; setOpen: (open: boolean) => void; children: ReactNode }) {
  return (
    <div className="steps" ref={open ? revealDetails : undefined}>
      <button type="button" className="steps__toggle" aria-expanded={open} onClick={() => setOpen(!open)}
        title={open ? "Hide details" : "Show details"}>
        {open ? <IconChevronDown aria-hidden="true" /> : <IconChevronRight aria-hidden="true" />}
        <span className="u-truncate">{label}</span>
      </button>
      {open ? <div className="steps__body">{children}</div> : null}
    </div>
  );
}

function Provenance({ info }: { info: RunInfo }) {
  return (
    <div className="u-muted run-provenance">
      {agentName(info)}{info.provider === "external" ? " · Outside agent" : ` · ${profile(info.provider)?.scripted ? "Scripted replies" : info.model || "Unknown model"}`}
      {!profile(info.provider)?.scripted && info.requestedModel && info.requestedModel !== info.model ? ` (requested ${info.requestedModel})` : ""}
      {info.effort ? ` · ${info.effort} reasoning` : ""}
      {info.inputRevision != null ? ` · Revision ${info.inputRevision}` : ""}
    </div>
  );
}

/** A review that waits outside this transcript's canvas (A-09b): one file-aware sentence with the
 * amber review glyph. No badge, container or pretend navigation. */
function ReviewElsewhere({ fileId }: { fileId: string }) {
  const name = useFile(fileId).data?.name;
  return (
    <div className="run-outcome run-outcome--review" role="status">
      <IconFiles aria-hidden="true" />
      <span className="u-truncate">{name ? <>Awaiting review in <strong>{name}</strong></> : "Awaiting review in another file"}</span>
    </div>
  );
}

/** One run in the transcript (Atelier A-09b · Conversation): the request and the reply at one
 * reading size, then what needs a decision, then how the result was produced. The companion and
 * provider show at attention points only: the latest reply, active work and failures. */
export function RunMessages({ run, live, fileId, sessionId, projectId, onFork, busy, latest = true }: { busy: boolean; projectId: string; run: SessionRun | null; live: RunState | null; fileId: string; sessionId: string | null; onFork: (runId: string) => void; latest?: boolean }) {
  const { info, steps, text } = transcriptRun(run, live);
  const [open, setOpen] = useState(false);
  // Runs inherited from the session this one was forked from: history, no actions.
  const history = !!sessionId && !!info.sessionId && info.sessionId !== sessionId;
  const status = info.status;
  const running = status === "running";
  const here = !run || run.fileId === fileId;
  const retry = (latest || !continuing(info)) && here && !history && info.sessionId === sessionId && info.projectId === projectId ? retryRequest(info) : null;
  const current = live?.events.at(-1);
  // Layers by the names the run gives them (the ones it adds exist only in its draft), else the document's.
  const staged = useMemo(() => stagedNames(live?.ops ?? []), [live?.ops]);
  const { answer, narration } = runPresentation(status, text, info.summary, info.error);
  // What Remember saves: the recorded result of an applied run, the text of an answer.
  const remembered = status === "applied" ? info.summary?.trim() || text.trim() : text.trim() || info.summary?.trim();
  const cleanCheck = status === "applied" && (!info.work || info.work.state === "checked") && here && !history && verificationClean(info.verification);
  const canRemember = !!sessionId && !history && !!remembered && (status === "completed" || status === "applied");
  const canVersion = status === "applied" && here && !history;
  // The previous footer only showed for settled runs; Fork keeps that predicate.
  const canFork = !history && !isActiveRun(status);
  const actions = canRemember || canVersion || canFork;
  const review = status === "awaitingReview" || status === "rejected"
    || ((status === "applied" || status === "reverted") && (info.mode === "suggest" || !!info.gate));
  const identity = !history && (latest || running || status === "awaitingReview" || status === "failed");
  // The receipt tells which failed steps a person should see: changes nothing made. Without one, all of them.
  const unmade = unmadeSteps(info, steps);
  const shown = (st: StepView, i: number) => open || unmade.has(i) || (!running && !info.work && !st.ok);
  const visibleSteps = steps.flatMap((st, i) => shown(st, i) ? [<Step key={i} st={st} review={review} />] : []);

  return (
    <div className="msg-exchange" data-history={history || undefined}>
      <div className="msg msg--user" data-history={history || undefined}>
        {info.skill ? (
          <p>
            <span className="msg__skill">/{info.skill}</span>
            {info.prompt.startsWith(`Run the skill /${info.skill}`) ? null : ` ${info.prompt}`}
          </p>
        ) : (
          <p>{info.prompt}</p>
        )}
        {info.steering?.map((text, i) => <p key={i}><span className="u-muted">Follow-up · </span>{text}</p>)}
        <SentScope scope={info.scope ?? []} />
      </div>
      <div className="msg msg--ai" data-status={status} data-history={history || undefined}>
        {identity ? <div className="msg__agent"><span className="pixel-companion" aria-hidden />{agentName(info)}</div> : null}
        {status === "failed" ? (
          <div className="run-outcome" data-tone="danger">
            <IconError aria-hidden="true" /> <span>Run failed</span>
          </div>
        ) : null}
        <WorkSummary info={info} nameOf={here ? id => staged.get(id) || docSnapshot().doc?.get(id)?.name || id : undefined} links={here && (status === "applied" || status === "completed")
          ? (scope) => <SentScope scope={scope} /> : undefined} />
        {answer ? <p className="msg__text" role={status === "failed" ? "alert" : undefined}>{status === "failed" ? answer : <ChatText text={answer} />}</p> : null}
        {/* Warnings and permission requests' results never fold away. */}
        {info.warnings?.map((warning, i) => <p className="msg__warning" role="status" key={i}><IconWarning aria-hidden="true" />{warning}</p>)}
        {running ? (
          <p className="msg__live" role="status">
            {current?.kind === "toolStarted" ? `${current.native?.label ?? operationLabel(current.name)}…` : "Working…"}
          </p>
        ) : null}
        {/* Outside details, keep refused changes nothing made visible once. */}
        {!open && visibleSteps.length ? <div className="steps__failed">{visibleSteps}</div> : null}
        <NativeReceipt projectId={projectId} steps={steps} />
        {status === "awaitingReview" && !history ? (
          here && live?.info === info ? <ReviewCard run={live} /> : here ? (
            // This canvas, but its review isn't loaded in this tab (yet): say so, no actions.
            <div className="run-outcome run-outcome--review" role="status">
              <IconReview aria-hidden="true" /><span>Awaiting review on this canvas</span>
            </div>
          ) : <ReviewElsewhere fileId={run!.fileId} />
        ) : null}
        {status === "applied" ? (
          <div role="status" className="run-outcome" data-tone="success">
            <IconCheck aria-hidden="true" /> <span>Applied to canvas</span>
            {here && !history ? (
              <button type="button" className="run-outcome__action" onClick={() => void revertRun(info.runId)}>
                <IconUndo aria-hidden="true" /> Undo run
              </button>
            ) : null}
          </div>
        ) : null}
        {/* Applied partial work: the reply may end mid-thought, so say why it stopped. */}
        {status === "applied" && info.stoppedEarly ? (
          <p className="run-card__note" data-tone="neutral"><IconWaiting aria-hidden="true" /> {stoppedAppliedNote(info.stoppedEarly)}</p>
        ) : null}
        {/* Accepted: the record stays, and its fixes can run now that the layers are on the canvas. */}
        {status === "applied" && here && !history && !cleanCheck ? <VerificationLine verification={info.verification} runId={info.runId} fixable /> : null}
        {status === "reverted" ? (
          <div role="status" className="run-outcome" data-tone="muted">
            <IconUndo aria-hidden="true" /> <span>Undone on the canvas</span>
          </div>
        ) : null}
        {status === "rejected" || status === "cancelled" ? (
          <div role="status" className="run-outcome" data-tone="muted">
            {status === "rejected" ? <IconClose aria-hidden="true" /> : <IconRectangle aria-hidden="true" />}
            <span>
              {status === "rejected" ? "Rejected canvas edits" : "Stopped"}
              {info.error && info.error !== answer ? ` · ${info.error}` : ""}
            </span>
          </div>
        ) : null}
        {retry && <RetryAction info={info} fileId={fileId} busy={busy} size="md" />}
        <RunDetails open={open} setOpen={setOpen} label={running ? <RunProgress info={info} /> : detailsLabel(steps.length, durationBetween(info.createdAt, info.finishedAt), info)}>
          {visibleSteps.length ? <div className="steps__list">{visibleSteps}</div> : null}
          {cleanCheck ? <VerificationLine verification={info.verification} runId={info.runId} fixable /> : null}
          <Provenance info={info} />
          {narration ? <p className="msg__narration"><ChatText text={narration} /></p> : null}
          {actions ? (
            <div className="msg__foot">
              {canRemember && (
                <RememberAnswer answer={remembered!} projectId={projectId} fileId={run?.fileId ?? fileId} sessionId={sessionId!} runId={info.runId} scope={info.scope ?? []} />
              )}
              {canVersion ? <RunVersionLink fileId={fileId} runId={info.runId} /> : null}
              {canFork ? (
                <Tooltip content="A new session that continues from this point">
                  <button type="button" className="msg__fork" onClick={() => onFork(info.runId)}>
                    <IconBranch aria-hidden="true" /> Fork from here
                  </button>
                </Tooltip>
              ) : null}
            </div>
          ) : null}
        </RunDetails>
      </div>
    </div>
  );
}
