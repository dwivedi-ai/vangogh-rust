import type { ResearchSession, RunInfo, StepSummary } from "@vangogh/engine";
import { Button, Field, IconButton, Input, PanelHeader, ScrollArea, Spinner } from "@vangogh/ui";
import { IconArrowLeft, IconClose, IconPlus, IconResearch } from "@vangogh/ui/icons";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { api } from "../../api";
import { RuntimePicker, useRuntimeChoice } from "../../components/ModelSelect";
import { defaultModelLabel, metered, providerKey, providerName, useApp } from "../../state/app";
import { errorMessage, keys, reread, useAiPolicy, useResearchSession, useStartResearchPlan } from "../../api/queries";
import { refreshSessions, reportAiError } from "./runs";
import { plural } from "../../lib/text";
import { hrefFor } from "../../navigation";
import { useLibrariesModal } from "../libraries/state";
import { ResearchProgress } from "./ResearchProgress";
import { budgetText, closeResearchForm, MAX_QUESTIONS, openResearchForm, useResearchForm } from "./researchDraft";
import { useEditor } from "../store";

/*
 * Research mode's entry (S4.6c): the form (what to find out + three skippable fields, decision 7)
 * and, in the research session, the plan card — the proposed questions, editable, with the budget
 * in real units before anything is searched (decision 8). Start runs the research on the plan.
 */

/** Sessions ▸ ＋ ▸ Research…: what to find out, and three fields the plan run infers when skipped. */
export function ResearchForm({ fileId }: { fileId: string }) {
  const initialKey = useEditor((s) => providerKey(s.activeSessionId, fileId));
  const key = `research:${fileId}`;
  const route = useRuntimeChoice(key, initialKey);
  const { request: agent, issue } = route;
  const initial = useResearchForm();
  const [question, setQuestion] = useState(initial.question ?? "");
  const [audience, setAudience] = useState(initial.answers?.audience ?? "");
  const [goal, setGoal] = useState(initial.answers?.goal ?? "");
  const [fixed, setFixed] = useState(initial.answers?.fixed ?? "");
  const [busy, setBusy] = useState(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const id = useId();
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!question.trim() || busy || issue) return;
    const initial = useEditor.getState();
    setBusy(true);
    try {
      const started = await api.startResearch(fileId, { ...agent, question: question.trim(), audience: audience.trim(), goal: goal.trim(), fixed: fixed.trim() });
      // Research creates its own session. Leave the original conversation's routing intact.
      if (agent.provider) useApp.getState().pinProvider(agent.provider, key, started.sessionId, route);
      const current = useEditor.getState();
      if (current.projectId === initial.projectId) refreshSessions();
      if (!mounted.current || current.fileId !== initial.fileId || current.activeSessionId !== initial.activeSessionId) return;
      closeResearchForm();
      useEditor.getState().openSession(started.sessionId);
    } catch (err) {
      reportAiError(err, "Couldn't start the research");
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <PanelHeader title="New research" actions={<IconButton label="Back to sessions" icon={<IconArrowLeft />} size="sm" onClick={closeResearchForm} />} />
      <ScrollArea>
        <form className="rs-form" aria-label="New research" onSubmit={(e) => void submit(e)}>
          <p className="rs-form__intro">
            Your agent proposes questions and a budget for review. Research saves notes in <b>Libraries ▸ Research</b>. Native tools use the agent’s own permissions.
          </p>
          <div className="sess-head__controls">
            <RuntimePicker sessionKey={key} initialKey={initialKey} />
          </div>
          {issue && <p role="status" className="rs-form__intro">{issue}</p>}
          {metered(route.runtime) && <p className="rs-form__intro">Planning and research use your metered account.</p>}
          <Field label="What should it find out?" htmlFor={`${id}-q`}>
            <textarea
              id={`${id}-q`}
              className="rs-form__question"
              rows={3}
              autoFocus
              required
              maxLength={500}
              placeholder="e.g. How should the blog's posts read for first-time visitors?"
              value={question}
              onChange={(e) => setQuestion(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) void submit(e);
              }}
            />
          </Field>
          <p className="rs-form__skip">Optional — skip any, and research infers it from the project.</p>
          <Field label="Who must it work for first?" htmlFor={`${id}-a`}>
            <Input id={`${id}-a`} maxLength={500} placeholder="Skip: inferred" value={audience} onChange={(e) => setAudience(e.target.value)} />
          </Field>
          <Field label="The one thing a first-time visitor should do" htmlFor={`${id}-g`}>
            <Input id={`${id}-g`} maxLength={500} placeholder="Skip: inferred" value={goal} onChange={(e) => setGoal(e.target.value)} />
          </Field>
          <Field label="Anything fixed?" htmlFor={`${id}-f`}>
            <Input id={`${id}-f`} maxLength={1000} placeholder="Brand, stack, pages that stay… (skip: none)" value={fixed} onChange={(e) => setFixed(e.target.value)} />
          </Field>
          <div className="rs-form__actions">
            <Button variant="ghost" size="sm" onClick={closeResearchForm}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" size="sm" disabled={!question.trim() || !!issue} loading={busy}>
              Plan research
            </Button>
          </div>
        </form>
      </ScrollArea>
    </>
  );
}

/** A started plan is durable. Only the latest run tells us whether it is still running. */
export function ResearchPlanCard({ projectId, fileId, sessionId, run, steps = [] }: {
  projectId: string; fileId: string; sessionId: string; run: Pick<RunInfo, "runId" | "status" | "stoppedEarly">;
  steps?: readonly StepSummary[];
}) {
  const q = useResearchSession(projectId, sessionId, true);
  const qc = useQueryClient();
  const [review, setReview] = useState<string>();
  useEffect(() => void reread(qc, { queryKey: keys.researchSession(projectId, sessionId) }), [run.runId, run.status, qc, projectId, sessionId]);
  const session = q.data;
  const error = q.isError && <div className="rs-started" role="alert">
    {errorMessage(q.error)}
    <Button variant="ghost" size="sm" onClick={() => void q.refetch()}>Reload plan</Button>
  </div>;
  if (!session) return error;
  const active = run.status === "running";
  if (!session.plan) return <>{error}{!active && <div className="rs-started">
    No plan was saved.
    <Button variant="ghost" size="sm" onClick={() => openResearchForm(session.question, session.answers)}>Review request</Button>
  </div>}</>;
  if (session.started && (active || review !== run.runId)) {
    const stopped = run.status === "failed" || run.status === "cancelled" || !!run.stoppedEarly;
    const summary = active ? `Researching ${plural(session.plan.questions.length, "question")}` :
      `${stopped ? "Research stopped" : "Research finished"} · ${plural(session.notes.length, "note")} saved`;
    return <>{error}<section className="rs-plan" aria-label="Research progress">
      <details open={active}>
        <summary>{summary}</summary>
        <ResearchProgress active={active} questions={session.plan.questions} steps={steps} />
      </details>
      <div className="rs-plan__actions">
        {!active && (stopped || !session.notes.length) && <Button variant="ghost" size="sm" onClick={() => setReview(run.runId)}>Review plan</Button>}
        <Button variant="ghost" size="sm" onClick={() => {
          void qc.invalidateQueries({ queryKey: keys.researchNotes(projectId) });
          useLibrariesModal.getState().show("research");
        }}>Open notes</Button>
      </div>
    </section></>;
  }
  // Re-reading the same plan preserves edits, including when a start is refused.
  return <>{error}<Plan key={JSON.stringify(session.plan.questions)} session={session} projectId={projectId} fileId={fileId} afterRunId={run.runId}
    disabled={active || q.isError} close={session.started ? () => setReview(undefined) : undefined} /></>;
}

function Plan({ session, projectId, fileId, afterRunId, disabled, close }: {
  session: ResearchSession; projectId: string; fileId: string; afterRunId: string; disabled: boolean; close?: () => void;
}) {
  const plan = session.plan!;
  const [questions, setQuestions] = useState<string[]>(plan.questions);
  const start = useStartResearchPlan(projectId);
  const { request: agent, issue, runtime } = useRuntimeChoice(session.sessionId);
  const policy = useAiPolicy(projectId);
  const kept = questions.map((x) => x.trim()).filter(Boolean);
  // The server's estimate for each count of questions (1 to MAX_QUESTIONS).
  const estimate = session.estimates?.[Math.min(Math.max(kept.length, 1), MAX_QUESTIONS) - 1];
  const edit = (i: number, v: string) => setQuestions((qs) => qs.map((x, j) => (j === i ? v : x)));
  return (
    <section className="rs-plan" aria-label="Research plan">
      <header className="rs-plan__head">
        <IconResearch aria-hidden="true" />
        <span className="u-truncate">Research plan · edit the questions, then start</span>
      </header>
      {runtime && <p className="rs-plan__meta">
        {providerName(runtime.provider)} · {agent.model || defaultModelLabel(runtime)}
        {metered(runtime) && " · metered"}
      </p>}
      {close && <p className="rs-plan__meta">Saved notes stay in the library. Remove answered questions before starting a new run.</p>}
      <ol className="rs-plan__questions">
        {questions.map((text, i) => (
          <li key={i} className="rs-plan__q">
            <span className="rs-plan__n u-num">R{i + 1}</span>
            <textarea aria-label={`Question ${i + 1}`} rows={2} maxLength={300} value={text} onChange={(e) => edit(i, e.target.value)} />
            <IconButton label={`Remove question ${i + 1}`} icon={<IconClose />} size="sm" disabled={questions.length <= 1} onClick={() => setQuestions((qs) => qs.filter((_, j) => j !== i))} />
          </li>
        ))}
      </ol>
      {questions.length < MAX_QUESTIONS ? (
        <button type="button" className="rs-plan__add" onClick={() => setQuestions((qs) => [...qs, ""])}>
          <IconPlus aria-hidden="true" /> Add a question
        </button>
      ) : null}
      {plan.perspectives.length ? <p className="rs-plan__meta">Asked as: {plan.perspectives.join(", ")}</p> : null}
      {estimate && <p className="rs-plan__budget u-num">
        {budgetText(estimate)} <span className="rs-plan__estimate">(estimate)</span>
      </p>}
      {policy.error && <p role="alert" className="rs-plan__error">{errorMessage(policy.error)}</p>}
      {policy.data?.researchWeb === false && <p className="rs-plan__meta">
        Web search is off. Native tools have their own permissions.{" "}
        <a className="act-link" href={hrefFor({ to: "/projects/$projectId", params: { projectId }, hash: "settings" })}>Project settings</a>
      </p>}
      {issue && <p role="status" className="rs-plan__meta">{issue}</p>}
      {start.isError ? (
        <p className="rs-plan__error" role="alert">
          {errorMessage(start.error)}
        </p>
      ) : null}
      <div className="rs-plan__actions">
        {close && <Button variant="ghost" size="sm" disabled={start.isPending} onClick={close}>Cancel</Button>}
        {start.isPending ? <Spinner label="Starting" /> : null}
        <Button
          variant="primary"
          size="sm"
          disabled={disabled || !kept.length || start.isPending || start.isSuccess || !!issue}
          onClick={() => start.mutate({ fileId, sessionId: session.sessionId, afterRunId, questions: kept, agent }, {
            onSuccess: close,
            onSettled: () => refreshSessions(session.sessionId),
          })}
        >
          Start research
        </Button>
      </div>
    </section>
  );
}
