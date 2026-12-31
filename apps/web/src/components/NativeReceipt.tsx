import { hrefFor } from "../navigation";
import { useState } from "react";
import { errorMessage, useResearchNote } from "../api/queries";
import type { StepSummary } from "../api";
import { plural } from "../lib/text";
import { AssetReference } from "./NoteBody";

function Note({ projectId, id }: { projectId: string; id: string }) {
  const note = useResearchNote(projectId, id);
  if (note.isPending) return <span role="status">Opening {id}…</span>;
  if (note.error) return <span role="alert">{errorMessage(note.error)}</span>;
  // Notes can contain arbitrary downloaded text. Never render HTML or embeds.
  return <pre style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>{note.data.content}</pre>;
}

function Evidence({ steps, projectId }: { steps: readonly StepSummary[]; projectId?: string }) {
  const [open, setOpen] = useState<string | null>(null);
  const notes = steps.filter((s) => s.tool === "save_reference" || (s.ok && ["save_note", "save_research_note", "read_research_note"].includes(s.tool)));
  if (!notes.length) return null;
  return <details>
    <summary>Research · {plural(notes.length, notes.some(s => s.tool === "save_reference") ? "action" : "note action")}</summary>
    {notes.map((step, i) => {
      if (step.tool === "save_reference" && step.ok) {
        const [verb, pin] = step.summary.split(" ");
        return <div key={i}>{verb} <AssetReference projectId={projectId} text={pin ?? step.summary} /> · Canvas undo keeps this file.</div>;
      }
      const id = step.summary.match(/\bR-\d{3,}\b/)?.[0];
      return <div key={i}>
        <div dir="auto">{step.summary}</div>
        {projectId && id && <button type="button" onClick={() => setOpen(open === id ? null : id)}>
          {open === id ? "Close" : "Open"} {id}
        </button>}
      </div>;
    })}
    {projectId && open && <Note projectId={projectId} id={open} />}
  </details>;
}

type ReceiptGroup = "canvas" | "saved" | "external" | "failed";

/** Where each native action stands after Undo (Atelier A-05b): written files are kept, other
 * native actions happened outside vanGogh, failed ones changed nothing. Canvas edits are a
 * group only when the caller knows the run can be undone. Empty groups are left out. */
export function receiptGroups(native: readonly StepSummary[], canvasUndo = false): { group: ReceiptGroup; steps: StepSummary[] }[] {
  const of = (group: ReceiptGroup) => native.filter((s) =>
    !s.ok ? group === "failed" : s.native?.effect === "files" ? group === "saved" : group === "external");
  return [
    ...(canvasUndo ? [{ group: "canvas" as const, steps: [] }] : []),
    ...(["saved", "external", "failed"] as const).map((group) => ({ group, steps: of(group) })).filter((g) => g.steps.length),
  ];
}

const GROUP_LABEL: Record<ReceiptGroup, string> = {
  canvas: "Canvas · Undo available",
  saved: "Saved · kept after Undo",
  external: "External · outside Undo",
  failed: "Not completed",
};

/** Native tools report completed operations separately from vanGogh's staged canvas edits.
 * Keep their summaries readable after review, even when the chronological steps collapse.
 * `canvasUndo`: the run was applied and can still be undone in its file. */
export function NativeReceipt({ steps, projectId, canvasUndo }: { steps: readonly StepSummary[]; projectId?: string; canvasUndo?: boolean }) {
  const native = steps.filter((s) => s.native);
  const evidence = <Evidence steps={steps} projectId={projectId} />;
  if (!native.length) return evidence;
  const files = native.filter((s) => s.native?.effect === "files" && s.ok);
  // A receipt can name arbitrary native paths. Use one unambiguous local
  // path as a search term only. Never navigate to an agent-supplied URL.
  const asset = files.length === 1 && !files[0]!.summary.includes(" · ")
    ? files[0]!.summary.match(/^(?:Add|Update) (?:.*\/)?assets\/(.+)$/)?.[1] : undefined;
  const failed = native.filter((s) => !s.ok).length;
  return (
    <div className="native-receipt">
      <details>
        <summary>
          {plural(native.length, "native action")}
          {files.length > 0 && " · Files changed"}
          {failed > 0 && ` · ${failed} failed`}
        </summary>
        {receiptGroups(native, canvasUndo).map(({ group, steps }) => (
          <section key={group} className="native-receipt__group" data-group={group} aria-label={GROUP_LABEL[group]}>
            <h4>{GROUP_LABEL[group]}</h4>
            {group === "canvas" ? <p>Undo run reverts the design edits.</p> : <ol>
              {steps.map((s, i) => (
                <li key={i} data-failed={!s.ok || undefined}>
                  <strong>{s.native?.label}{!s.ok && " · Failed"}</strong>
                  <div dir="auto">{s.summary}</div>
                </li>
              ))}
            </ol>}
          </section>
        ))}
      </details>
      {files.length > 0 && projectId && files.some((s) => s.summary.includes("assets/")) &&
        <a href={hrefFor({ to: "/projects/$projectId", params: { projectId }, search: { asset: asset || undefined }, hash: "assets" })} target="_blank" rel="noopener noreferrer">Open project assets</a>}
      {evidence}
      <span className="u-muted">Reject and Undo only affect canvas edits.</span>
    </div>
  );
}
