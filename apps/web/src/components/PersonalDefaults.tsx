import type { PersonalChoice, PersonalDefaults } from "@vangogh/engine";
import { Button, Dialog, DialogContent, Field, Input } from "@vangogh/ui";
import { useEffect, useState } from "react";
import { personalDefaults, saveDefaults } from "../state/personal";
import { SettingsRow } from "./SettingsRow";

type Edit = { index: number; forget?: boolean; initial: PersonalDefaults };

export function PersonalDialog({ edit, draft, close, saved }: {
  edit?: Edit;
  draft?: PersonalChoice;
  close: () => void;
  saved: () => void;
}) {
  const [initial] = useState(() => edit?.initial ?? personalDefaults());
  const previous = edit ? edit.initial.choices[edit.index] : draft;
  const [text, setText] = useState(previous?.text ?? "");
  const [reason, setReason] = useState(previous?.reason ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const forget = edit?.forget;

  async function submit() {
    setBusy(true);
    const choices = [...initial?.choices ?? []];
    const choice = { text: text.trim(), reason: reason.trim() || undefined };
    if (!edit) choices.push(choice);
    else if (forget) choices.splice(edit.index, 1);
    else choices[edit.index] = choice;
    try {
      await saveDefaults(initial?.revision, choices);
      saved();
    } catch (err) {
      setBusy(false);
      setError(err instanceof Error ? err.message : "Allow browser storage to save personal defaults.");
    }
  }

  return <Dialog open onOpenChange={(open) => { if (!open && !busy) close(); }}>
    <DialogContent title={forget ? "Forget personal default?" : "Personal design default"}
      description={forget ? "Future requests will omit this choice. Earlier agent conversations are unchanged."
        : "Stored in this browser profile. Your chosen design agent receives it across projects for open choices and may reflect it in shared work. Leave out secrets and project details."}
      footer={<>
        <Button variant="ghost" autoFocus={forget} disabled={busy} onClick={close}>Cancel</Button>
        <Button loading={busy} variant={forget ? "danger" : "primary"} disabled={!text.trim()} onClick={submit}>
          {forget ? "Forget" : "Use across projects"}
        </Button>
      </>}>
      {forget ? <p className="guidance-text">{text}</p> : <>
        <Field label="Preference" htmlFor="personal-text">
          <textarea id="personal-text" className="guidance-input" autoFocus rows={3} disabled={busy}
            value={text} onChange={e => setText(e.target.value)} />
        </Field>
        <Field label="Reason (optional)" htmlFor="personal-reason">
          <Input id="personal-reason" disabled={busy} value={reason} onChange={e => setReason(e.target.value)} />
        </Field>
      </>}
      {error && <p role="alert" className="dialog-note" data-tone="danger">{error}</p>}
    </DialogContent>
  </Dialog>;
}

export function PersonalSettings() {
  const [current, setCurrent] = useState(personalDefaults);
  const [edit, setEdit] = useState<Edit | "new">();
  useEffect(() => {
    const refresh = () => setCurrent(personalDefaults());
    window.addEventListener("storage", refresh);
    return () => window.removeEventListener("storage", refresh);
  }, []);
  return <>
    <SettingsRow label="Personal design defaults" desc="Optional choices for design requests across projects in this browser profile. The brief and project decisions take priority.">
      <Button size="sm" onClick={() => setEdit("new")}>Add default</Button>
    </SettingsRow>
    {current?.choices.map((item, index) => (
      <SettingsRow key={index} label={item.text} desc={item.reason}>
        <div className="guidance-actions">
          <Button size="sm" onClick={() => setEdit({ index, initial: current })}>Edit</Button>
          <Button size="sm" variant="ghost" onClick={() => setEdit({ index, initial: current, forget: true })}>Forget</Button>
        </div>
      </SettingsRow>
    ))}
    {edit && <PersonalDialog edit={edit === "new" ? undefined : edit}
      saved={() => { setCurrent(personalDefaults()); setEdit(undefined); }} close={() => setEdit(undefined)} />}
  </>;
}
