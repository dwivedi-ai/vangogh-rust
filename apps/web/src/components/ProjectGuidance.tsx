import { Button, Dialog, DialogContent, Field, Input, Skeleton } from "@vangogh/ui";
import { IconChevronRight, IconHistory, IconPencil, IconPlus, IconReplace, IconResearch, IconTrash, IconWorkingNote } from "@vangogh/ui/icons";
import { useState } from "react";
import type { DecisionInput, GuidanceChange, ProjectDecision, ProjectGuidance as Guidance } from "../api";
import { errorMessage, useChangeGuidance, useProjectGuidance } from "../api/queries";
import { DecisionEvidence } from "./DecisionEvidence";
import { PersonalDialog } from "./PersonalDefaults";
import { SettingsRow } from "./SettingsRow";

type Editor =
  | { kind: "brief"; brief: string }
  | { kind: "remember"; draft?: DecisionInput }
  | { kind: "edit" | "supersede" | "forget"; previous: ProjectDecision };

const titles = {
  brief: "Edit project brief",
  remember: "Remember a decision",
  edit: "Edit decision",
  supersede: "Supersede decision",
  forget: "Forget decision?",
};
const icons = { brief: <IconResearch />, remember: <IconWorkingNote />, edit: <IconPencil />, supersede: <IconHistory />, forget: null };

export function GuidanceDialog({ projectId, editor, current, close, onSaved }: {
  projectId: string;
  editor: Editor;
  current?: Guidance;
  onSaved?: (personal?: boolean) => void;
  close: () => void;
}) {
  const change = useChangeGuidance(projectId);
  const [revision] = useState(current?.revision ?? (current && !current.brief && !current.decisions.length ? "empty" : undefined));
  const prior = "previous" in editor ? editor.previous : undefined;
  const draft = editor.kind === "remember" ? editor.draft : undefined;
  const [text, setText] = useState(editor.kind === "brief" ? editor.brief : editor.kind === "edit" ? editor.previous.text : draft?.text ?? "");
  const [topic, setTopic] = useState(prior?.topic ?? "");
  const [scope, setScope] = useState(prior?.scope ?? draft?.scope ?? "");
  const [reason, setReason] = useState(editor.kind === "edit" ? editor.previous.reason ?? "" : draft?.reason ?? "");
  const [source, setSource] = useState(editor.kind === "edit" ? editor.previous.source ?? "" : draft?.source ?? "");
  const stale = editor.kind === "brief" ? current?.brief !== editor.brief :
    prior && JSON.stringify(prior) !== JSON.stringify(current?.decisions.find((d) => d.id === prior.id));
  const [personal, setPersonal] = useState(false);
  const forget = editor.kind === "forget";
  const brief = editor.kind === "brief";

  if (personal) return <PersonalDialog draft={{ text, reason }} close={() => setPersonal(false)}
    saved={() => { onSaved?.(true); close(); }} />;

  function submit() {
    const decision = {
      ...(draft?.layers && scope.trim() === draft.scope && { layers: draft.layers }),
      text: text.trim(), scope: scope.trim() || (prior?.scope ? "" : undefined),
      topic: topic.trim() || (prior?.topic ? "" : undefined),
      reason: reason.trim() || (editor.kind === "edit" && prior?.reason ? "" : undefined),
      source: source.trim() || (editor.kind === "edit" && prior?.source ? "" : undefined),
    };
    const update: GuidanceChange = editor.kind === "brief" ? { kind: "brief", brief: text }
      : editor.kind === "forget" ? { kind: "forget", id: editor.previous.id }
      : editor.kind === "edit" ? { kind: "edit", id: editor.previous.id, decision }
      : { kind: "remember", decision, supersedes: prior?.id };
    const guarded = revision && (prior || brief) ? { ...update, revision } : update;
    change.mutate(guarded, { onSuccess: () => { onSaved?.(); close(); } });
  }

  return (
    <Dialog open onOpenChange={(open) => { if (!open && !change.isPending) close(); }}>
      <DialogContent title={titles[editor.kind]} icon={forget ? undefined : icons[editor.kind]}
        width={forget ? "small" : editor.kind === "edit" ? "medium" : "large"}
        description={forget ? "Remove this from project memory permanently. Existing conversations stay intact." :
          editor.kind === "supersede" ? "The previous decision stays in history." :
          draft?.text ? "Review this suggestion from the answer. Only save wording you want agents to use in this project." :
          "Agents working on this project may receive this guidance."}
        footer={<>
          {editor.kind === "remember" && <Button variant="ghost" disabled={change.isPending}
            onClick={() => setPersonal(true)}>Save personally…</Button>}
          <Button variant="ghost" autoFocus={forget} data-autofocus={forget || undefined} disabled={change.isPending} onClick={close}>Cancel</Button>
          <Button variant={forget ? "danger" : "primary"} loading={change.isPending}
            disabled={!!stale || (!brief && !forget && !text.trim())} onClick={submit}>
            {forget ? "Forget" : brief ? "Save brief" : "Save decision"}
          </Button>
        </>}>
        {prior && editor.kind === "supersede" && <section className="dialog-section">
          <h3 className="dialog-section__label">Previous decision</h3>
          <p className="guidance-text">{prior.text}</p>
        </section>}
        {prior && forget && <p className="guidance-text">{prior.text}</p>}
        {!forget && <Field label={brief ? "Project brief" : "Decision"} htmlFor="guidance-text">
          <textarea className="guidance-input" id="guidance-text" autoFocus rows={brief ? 9 : 3}
            value={text} disabled={change.isPending} onChange={(e) => setText(e.target.value)}
            placeholder={brief ? "Describe the product, audience and constraints." : "Keep the order total visible at payment."} />
        </Field>}
        {!forget && !brief && <>
          <Field label="Scope (optional)" htmlFor="guidance-scope">
            <Input id="guidance-scope" value={scope} disabled={change.isPending} onChange={(e) => setScope(e.target.value)} placeholder="Whole project" />
          </Field>
          <Field label="Topic (optional)" htmlFor="guidance-topic">
            <Input id="guidance-topic" value={topic} disabled={change.isPending}
              onChange={(e) => setTopic(e.target.value)} placeholder="Name one choice, such as Body typeface" />
          </Field>
          <Field label="Reason (optional)" htmlFor="guidance-reason">
            <Input id="guidance-reason" value={reason} disabled={change.isPending} onChange={(e) => setReason(e.target.value)} />
          </Field>
          <Field label="Evidence (optional)" htmlFor="guidance-source">
            <Input id="guidance-source" value={source} disabled={change.isPending} onChange={(e) => setSource(e.target.value)} placeholder="R-001, asset reference or public URL" />
          </Field>
        </>}
        {stale && !change.isSuccess && <p role="alert" className="dialog-note" data-tone="danger">This guidance changed elsewhere. Copy any edits and reopen it to review the latest version.</p>}
        {change.error && <p role="alert" className="dialog-note" data-tone="danger">{errorMessage(change.error)}</p>}
      </DialogContent>
    </Dialog>
  );
}

export function ProjectGuidance({ projectId, readOnly = false }: { projectId: string; readOnly?: boolean }) {
  const { data, error, refetch, isFetching } = useProjectGuidance(projectId);
  const [editor, setEditor] = useState<Editor | null>(null);
  const retired = data?.decisions.filter((d) => d.retired) ?? [];
  const active = data?.decisions.filter((d) => !d.retired) ?? [];

  const decision = (d: ProjectDecision) => (
    <article key={d.id} className="set-row guidance-row">
      <div className="set-row__text">
        <strong className="set-row__label guidance-text">{d.text}</strong>
        <div className="set-row__desc guidance-meta">
          <span>{d.scope || "Whole project"}</span>
          {d.topic && <span>{d.topic}</span>}
          <time dateTime={d.createdAt}>{new Date(d.createdAt).toLocaleDateString()}</time>
          {d.retired && <span>Superseded</span>}
        </div>
        {data?.conflicts?.includes(d.id) && <p className="dialog-note" data-tone="danger">Different choices for this topic and scope. Edit or supersede the outdated decision.</p>}
        {d.reason && <p className="set-row__desc">{d.reason}</p>}
        {(d.source || d.scope?.startsWith("File ")) && <DecisionEvidence projectId={projectId} decision={d} />}
        {d.supersedes && <p className="set-row__desc">Replaces · {retired.find((r) => r.id === d.supersedes)?.text ?? "Previous decision"}</p>}
      </div>
      {!readOnly && <div className="set-row__control guidance-actions">
        {!d.retired && <>
          <Button size="sm" icon={<IconPencil />} onClick={() => setEditor({ kind: "edit", previous: d })}>Edit</Button>
          <Button size="sm" icon={<IconReplace />} onClick={() => setEditor({ kind: "supersede", previous: d })}>Supersede</Button>
        </>}
        <Button variant="ghost" size="sm" icon={<IconTrash />} onClick={() => setEditor({ kind: "forget", previous: d })}>Forget</Button>
      </div>}
    </article>
  );

  return (
    <section className="set-group project-settings" aria-label="Brief and memory">
      <h2 className="set-group__title"><IconResearch aria-hidden="true" />Brief and memory</h2>
      <div className="set-group__body">
        {error && <div className="set-row" role="alert"><div className="set-row__text">{errorMessage(error)}</div>
          <div className="set-row__control"><Button size="sm" loading={isFetching} onClick={() => void refetch()}>Try again</Button></div>
        </div>}
        {!data && !error && <div className="set-row"><Skeleton width="60%" /></div>}
        {data && <>
          <SettingsRow label="Project brief" desc={<span className="guidance-text">{data.brief || "Describe what you’re designing, who it’s for and what matters most."}</span>}>
            {!readOnly && <Button size="sm" icon={<IconPencil />} onClick={() => setEditor({ kind: "brief", brief: data.brief })}>Edit brief</Button>}
          </SettingsRow>
          <SettingsRow label="Project memory" desc="Agents can use the brief and relevant decisions in this project. Leave out secrets.">
            {!readOnly && <Button size="sm" icon={<IconPlus />} onClick={() => setEditor({ kind: "remember" })}>Remember a decision</Button>}
          </SettingsRow>
          {active.map(decision)}
          {retired.length > 0 && <details className="guidance-history">
            <summary><IconChevronRight aria-hidden="true" />Previous decisions ({retired.length})</summary>
            {retired.map(decision)}
          </details>}
          {editor && !readOnly && <GuidanceDialog projectId={projectId} editor={editor} current={data} close={() => setEditor(null)} />}
        </>}
      </div>
    </section>
  );
}
