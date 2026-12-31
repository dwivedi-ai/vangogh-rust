import { useMutation, useQueryClient } from "@tanstack/react-query";
import type { RunInfo } from "@vangogh/engine";
import { Button, Dialog, DialogContent, Field } from "@vangogh/ui";
import { IconBranch, IconScope, IconSessions, IconWarning } from "@vangogh/ui/icons";
import { useState } from "react";
import { api, type SessionInfo } from "../../api";
import { imageAssetUrl } from "../../api/assets";
import { errorMessage, keys, reread } from "../../api/queries";
import { pinnedModel } from "../../lib/sessions";
import { Link } from "../../navigation";
import { providerName } from "../../state/app";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { askAi } from "./runs";

type Queue = NonNullable<SessionInfo["queuedDirection"]>;

/** The server owns the queue. Opening a file, reconnecting or changing the
 * selected agent must never launch another native task from the browser. */
export function DirectionQueue({ queue, projectId, sessionId, fileId, first }: {
  queue: Queue; projectId: string; sessionId: string; fileId: string; first?: RunInfo;
}) {
  const [review, setReview] = useState(false);
  const qc = useQueryClient();
  const writable = useDoc((s) => s.status === "open" && !s.writeIssue);
  const scope = useDoc((s) => review && first?.scope.map(id => {
    const layer = s.doc?.get(id);
    return layer ? `${layer.name} (${id})` : `${id} (missing)`;
  }).join(", "));
  const missing = useDoc((s) => review && first?.scope.some((id) => !s.doc?.get(id)));
  const sameFile = queue.fileId === fileId;
  const source = first?.runId === queue.afterRunId && first.sessionId === sessionId && first.mode === "suggest" ? first : undefined;
  const canResume = !!(queue.issue && queue.revision && sameFile && writable && source?.provider && source.model && !missing);
  const update = useMutation({
    onMutate: () => {
      const { tool, rightTab, drawer } = useEditor.getState();
      return { tool, rightTab, drawer };
    },
    mutationFn: async (resume: boolean) => {
      if (!resume) return api.cancelDirection(projectId, sessionId, queue.afterRunId);
      if (!canResume || !queue.revision) throw new Error("Reopen the original design and review the saved request.");
      return api.resumeDirection(projectId, sessionId, queue.afterRunId, queue.revision);
    },
    onSuccess: (started, _resume, origin) => {
      setReview(false);
      const editor = useEditor.getState();
      if (origin?.tool !== editor.tool || origin.rightTab !== editor.rightTab || origin.drawer !== editor.drawer) return;
      if (started && editor.activeSessionId === started.sessionId && editor.fileId === fileId) {
        editor.setReviewRun(started.runId);
        editor.setReviewPanel(true);
      }
    },
    onSettled: () => Promise.all([
      reread(qc, { queryKey: keys.sessions(projectId), exact: true }),
      reread(qc, { queryKey: keys.session(projectId, sessionId) }),
    ]),
  });
  const failure = update.error && <p role="alert">{errorMessage(update.error)}</p>;
  return <div className="direction-queue">
    <details>
      <summary>{queue.issue ? "Direction B needs review" : "Direction B queued"}{source?.provider ? ` · ${providerName(source.provider)}` : ""}</summary>
      {queue.issue && <p>{queue.issue}</p>}
      {queue.prompt}
    </details>
    {queue.issue && (sameFile
      ? <Button size="sm" disabled={!canResume || update.isPending} onClick={() => setReview(true)}>Review B</Button>
      : <Link to="/files/$fileId" params={{ fileId: queue.fileId }} search={{ session: sessionId }}>Open file</Link>)}
    <Button size="sm" variant="ghost" disabled={update.isPending} onClick={() => update.mutate(false)}>Cancel B</Button>
    {!review && failure}
    {review && source && <Dialog open onOpenChange={(open) => { if (!update.isPending) setReview(open); }}>
      <DialogContent title="Start the saved direction?" icon={<IconBranch />} iconTone="ai" width="large"
        footer={<>
          <Button variant="ghost" disabled={update.isPending} onClick={() => setReview(false)}>Back</Button>
          <Button variant="primary" disabled={!canResume} loading={update.isPending} onClick={() => update.mutate(true)}>Start direction B</Button>
        </>}>
        {queue.issue && <p className="dialog-note" data-tone="review"><IconWarning aria-hidden="true" /><span>{queue.issue}</span></p>}
        <dl className="dialog-facts">
          <div><dt><IconSessions aria-hidden="true" data-tone="ai" />{providerName(source.provider)}</dt>
            <dd>{pinnedModel(source)}{source.effort && ` · ${source.effort} effort`}</dd></div>
          <div><dt><IconScope aria-hidden="true" data-tone="scope" />Canvas scope</dt><dd>{scope || "Whole file"}</dd></div>
        </dl>
        {missing && <p role="alert" className="dialog-note" data-tone="danger">Restore the missing layers or cancel B and choose a new scope.</p>}
        {!!source.images?.length && <div className="direction-images">
          {source.images.map((hash, i) => <img key={i} src={imageAssetUrl(fileId, null, hash)}
            title={hash} alt={`Original image ${i + 1}`} />)}
        </div>}
        <p className="direction-brief">{queue.prompt}</p>
        <p className="u-muted">Canvas edits use Suggest. External actions may change files and incur charges.</p>
        {failure}
      </DialogContent>
    </Dialog>}
  </div>;
}

/** Two Suggest runs from one draft. Opens with both briefs prefilled for editing. */
export function DirectionsDialog({ text, target, scope, images, onStart, onClose }: {
  text: string; target: string; scope: readonly string[]; images: readonly string[]; onStart: () => void; onClose: () => void;
}) {
  const [briefs, setBriefs] = useState(() => [
    text.trim() + "\nKeep the current structure and refine the visual hierarchy.",
    text.trim() + "\nExplore a different layout using the same content.",
  ]);
  const [busy, setBusy] = useState(false);
  const valid = briefs[0]!.trim() && briefs[1]!.trim() && briefs[0]!.trim() !== briefs[1]!.trim();

  async function start() {
    if (!valid || busy) return;
    setBusy(true);
    const first = await askAi({
      prompt: "Direction A\n" + briefs[0]!.trim(), nextDirection: "Direction B\n" + briefs[1]!.trim(),
      scope, images, suggestOnly: true, onSent: onStart,
    });
    setBusy(false);
    if (first) onClose();
  }

  return <Dialog open onOpenChange={(open) => { if (!busy && !open) onClose(); }}>
    <DialogContent title="Compare two proposals" icon={<IconBranch />} iconTone="ai" width="large"
      description={`${target[0]!.toUpperCase()}${target.slice(1)} · Uses about twice as much of your plan.`}
      footer={<>
        <Button variant="ghost" disabled={busy} onClick={onClose}>Cancel</Button>
        <Button variant="primary" disabled={!valid} loading={busy} onClick={() => void start()}>Try 2 directions</Button>
      </>}>
      {briefs.map((brief, i) => <Field key={i} label={i === 0 ? "Direction A" : "Direction B"} htmlFor={`direction-${i}`}>
        <textarea id={`direction-${i}`} className="guidance-input" rows={4} value={brief} disabled={busy}
          onChange={(e) => setBriefs(briefs.map((value, j) => i === j ? e.target.value : value))} />
      </Field>)}
      {!valid && <p role="alert" className="dialog-note" data-tone="danger">Give each direction a different brief.</p>}
      <p className="u-muted">B follows A on success, even across sessions. Both use Suggest, the same agent settings, scope and images. Either may act outside the canvas.</p>
    </DialogContent>
  </Dialog>;
}
