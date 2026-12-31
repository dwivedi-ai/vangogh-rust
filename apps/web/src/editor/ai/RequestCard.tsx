import { Button } from "@vangogh/ui";
import { IconAlert, IconChevronRight, IconFolder, IconHelp, IconLocked, IconPage, IconPermission, IconReview, IconTerminal, IconTool } from "@vangogh/ui/icons";
import { createPortal } from "react-dom";
import { useId, useState, type ReactNode } from "react";
import { errorMessage } from "../../api/queries";
import { answersFor, formReply, questionsFor, type Question, type RequestIcon } from "../../adapters/requests";
import type { PresentedRequest } from "./requestView";

export const REQUEST_ICONS: Record<RequestIcon, ReactNode> = {
  command: <IconTerminal />, file: <IconPage />, permission: <IconPermission />, trust: <IconFolder />, plan: <IconReview />,
  tool: <IconTool />, question: <IconHelp />, secret: <IconLocked />, unknown: <IconPermission />,
};

/** One waiting native request as a decision card (Atelier A-04b): plain title, the literal
 * operation, what it does, then the decisions the protocol offered. Raw data stays under
 * "Request details". `heading` is false inside a dialog, whose title already names it. In a dialog the
 * decisions move to its footer (`actionsSlot`, Q-04 881:1), every grant a quiet raised key: approving is
 * never the emphasised or implicit choice. */
export function RequestCard({ request: { method, params, view }, runId, reply, onStop, heading = true, actionsSlot }: {
  request: PresentedRequest; runId: string; reply: (result: unknown) => Promise<void>; onStop?: () => void; heading?: boolean;
  actionsSlot?: HTMLElement | null;
}) {
  const id = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [answers, setAnswers] = useState(new Map<string, string[]>());
  const [other, setOther] = useState(new Map<string, string>());
  const [raw, setRaw] = useState("");
  const questions = view.form === "questions" ? questionsFor(params) : null;
  const form = view.form === "questions" && !questions ? "custom" : view.form;

  async function send(result: unknown) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await reply(result);
      setAnswers(new Map());
      setOther(new Map());
      setRaw("");
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }
  const values = (q: Question) => [...answers.get(q.id) ?? [], other.get(q.id) ?? ""].filter((v) => v.trim());
  const button = (label: string, result: unknown, variant: "primary" | "secondary" | "ghost") =>
    <Button key={label} size="sm" variant={variant} disabled={busy} onClick={() => void send(result)}>{label}</Button>;
  const jsonReply = (mcp: boolean) => (
    <div className="request-card__json">
      <label>{mcp ? "Form values · JSON" : "Native response · JSON"}
        <textarea rows={3} value={raw} spellCheck={false} dir="ltr" onChange={(e) => setRaw(e.target.value)} />
      </label>
      <Button size="sm" variant={mcp ? "primary" : "secondary"} disabled={busy} onClick={() => {
        try {
          const value: unknown = JSON.parse(raw);
          void send(mcp ? formReply(value) : value);
        } catch {
          setError("Enter valid JSON.");
        }
      }}>{mcp ? "Send to MCP server" : "Send response"}</Button>
    </div>
  );
  // The safe answer is quiet and first; the grant is the primary action.
  const lead = view.lead.map((d, i) => button(d.label, d.result,
    actionsSlot || view.lead.length === 1 ? "secondary" : i === view.lead.length - 1 ? "primary" : "ghost"));
  const more = <>
    {view.more.map((d) => button(d.label, d.result, "ghost"))}
    {view.unusual.map((d) => (
      <details key={JSON.stringify(d.details)}><summary><IconChevronRight aria-hidden="true" />Review additional decision</summary>
        <p>{d.consequence}</p>
        <pre dir="ltr">{JSON.stringify(d.details, null, 2)}</pre>
        {button("Apply this decision", d.result, "secondary")}
      </details>
    ))}
  </>;
  const hasMore = view.more.length > 0 || view.unusual.length > 0;
  const slotted = (node: ReactNode) => (actionsSlot ? createPortal(node, actionsSlot) : node);

  return (
    <section className="request-card" aria-labelledby={heading ? id : undefined}>
      {heading && <h3 id={id} className="request-card__title">{REQUEST_ICONS[view.icon]}<span>{view.title}</span></h3>}
      {view.literal && <pre className="request-card__literal" dir="ltr">{view.literal}</pre>}
      <p className="request-card__consequence">{view.consequence}</p>
      {view.warning && <p role="alert" className="request-card__warning">{actionsSlot ? <IconAlert aria-hidden="true" /> : null}<span>{view.warning}</span></p>}
      {questions && questions.map((q) => (
        <div key={q.id} className="request-card__question">
          <label>{q.question}
            <input type={q.isSecret ? "password" : "text"} autoComplete="off" value={other.get(q.id) ?? ""}
              placeholder={q.options?.length ? "Other answer" : undefined}
              onChange={(e) => {
                if (!q.multiSelect) setAnswers(new Map(answers).set(q.id, []));
                setOther(new Map(other).set(q.id, e.target.value));
              }} />
          </label>
          {q.multiSelect && <small>Choose any that apply.</small>}
          {q.options?.map((o) => {
            const selected = answers.get(q.id) ?? [];
            const pressed = selected.includes(o.label);
            return <Button key={o.label} size="sm" variant="secondary" title={o.description} aria-pressed={pressed} onClick={() => {
              if (!q.multiSelect) setOther(new Map(other).set(q.id, ""));
              const kept = q.multiSelect ? selected : [];
              setAnswers(new Map(answers).set(q.id, pressed ? kept.filter((v) => v !== o.label) : [...kept, o.label]));
            }}>{o.label}</Button>;
          })}
        </div>
      ))}
      {form === "mcp-form" && jsonReply(true)}
      {form === "custom" && jsonReply(false)}
      <details className="request-card__details">
        <summary><IconChevronRight aria-hidden="true" />Request details</summary>
        <pre dir="ltr">{`${method}\nRun ${runId}\n${JSON.stringify(params, null, 2)}`}</pre>
      </details>
      {error && <p role="alert" className="request-card__error">{actionsSlot ? <IconAlert aria-hidden="true" /> : null}<span>{error}</span></p>}
      {(lead.length > 0 || questions) && slotted(
        <div className="request-card__actions">
          {questions ? <>
            {button("Skip", answersFor([], values), "ghost")}
            <Button size="sm" variant="primary" disabled={busy || questions.some((q) => !values(q).length)} onClick={() =>
              void send(answersFor(questions, values))}>Send answers</Button>
          </> : lead}
        </div>,
      )}
      {hasMore && (view.hideMore
        ? <details className="request-card__more"><summary><IconChevronRight aria-hidden="true" />Other decisions</summary><div className="request-card__row">{more}</div></details>
        : <div className="request-card__more request-card__row">{more}</div>)}
      {view.custom && <details className="request-card__more"><summary><IconChevronRight aria-hidden="true" />Custom reply</summary>{jsonReply(false)}</details>}
      {(form === "custom" || form === "none") && onStop && (
        <Button size="sm" variant="secondary" className="request-card__stop" disabled={busy} onClick={onStop}>Stop run</Button>
      )}
    </section>
  );
}
