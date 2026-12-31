import { agentName, profile } from "../../adapters";
import { IconChevronRight, IconPermission, IconReview, IconThread, IconWaiting, IconWarning } from "@vangogh/ui/icons";
import { Button } from "@vangogh/ui";
import { BeforeAfter, RunActions } from "../ai/AiControls";
import { stoppedLabel, stoppedNote } from "../../lib/sessions";
import { plural } from "../../lib/text";
import { toolLabel } from "../ai/runs";
import { usePendingRuns, type Review } from "../review/useReview";
import { useReviewConflicts } from "../review/conflicts";
import { RunPicker } from "../review/RunPicker";
import { RunProgress } from "../ai/RunProgress";
import { useApp } from "../../state/app";
import { useEditor } from "../store";

/**
 * The bar is chrome floating over the canvas, like the tool dock: it keeps the app's theme even when the
 * canvas takes the page colour's theme (a dark page in Light), so Light shows a light bar (P-01 833:1).
 */
function useAppTheme(): string {
  const theme = useApp((s) => s.theme);
  const density = useApp((s) => s.density);
  const contrast = theme === "dark" && window.matchMedia?.("(prefers-contrast: more)").matches;
  return (contrast ? "dark-high-contrast" : theme) + (density === "compact" ? " compact" : "");
}

/** Last thing the AI said it did (a tool summary or its prose), for the working state. */
function lastActivity(review: Review): string {
  for (let i = review.run.events.length - 1; i >= 0; i--) {
    const e = review.run.events[i]!;
    if (e.kind === "toolStarted") return `${e.native?.label ?? toolLabel(e.name)}…`;
    if (e.kind === "text" && e.text.trim()) return e.text.trim().split("\n").at(-1)!;
    if (e.kind === "tool" && e.native) return e.summary;
    if (e.kind === "tool") return e.ok ? `${toolLabel(e.name)} · ${e.summary.replace(/^ok: /, "")}` : `${toolLabel(e.name)} failed`;
  }
  return "Starting…";
}

/**
 * Floating bar above the tool dock while an AI run works or waits for review (Atelier R-01): what
 * it suggests and how much, Before / After, Discuss, then Reject and the forward answer. While the
 * Review panel is open, the panel owns comparison and decisions, so a waiting run's bar steps aside.
 */
export function ReviewBar({ review }: { review: Review | null }) {
  const openSession = useEditor((s) => s.openSession);
  const theme = useAppTheme();
  const panel = useEditor((s) => s.reviewPanel);
  const check = useReviewConflicts(review?.run ?? null);
  const pending = usePendingRuns();
  if (!review) return null;
  const { run, preview } = review;
  const status = run.info.status;
  if (status !== "running" && status !== "awaitingReview") return null;
  const working = status === "running";
  if (!working && panel) return null;
  const sessionId = run.info.sessionId;
  const failed = preview?.failed ?? 0;
  const count = preview?.count ?? 0;
  const gate = run.info.gate;
  const stopped = run.info.stoppedEarly;
  const changes = plural(count, "change");
  const loading = !!run.preview;
  const attention = !working && !loading && (check.issue || failed > 0);
  // One status line: a glyph that says what kind of wait this is, then the specifics.
  const [glyph, line, detail] = working
    ? [null, `${lastActivity(review)}${count ? ` · ${changes} so far` : ""}`, run.info.prompt]
    : loading
      ? [<IconReview key="l" />, run.preview!.error ?? "Loading preview…", undefined]
      : gate
        ? [<IconPermission key="g" />, `${changes} · ${gate}`, "Destructive change: it needs your explicit confirmation, even in Apply mode."]
        : attention
          ? [<IconWarning key="a" />, `${changes} · ${failed ? `${failed} no longer apply` : "Check Review"}`, failed ? `${plural(failed, "staged change")} no longer apply. Open Review to inspect the conflicts.` : check.issue ?? undefined]
          : stopped
            ? [<IconWaiting key="s" />, `${changes} waiting · ${stoppedLabel(stopped)}`, stoppedNote(stopped)]
            : [<IconReview key="w" />, `${changes} waiting`, undefined];
  const extra = `${check.report?.recovered ? " · Recovered suggestion" : ""}${check.report?.acceptedSome ? " · Partially accepted" : ""}`;
  // An ordinary run's count opens Review; a gated one's stays passive (its answer is Review).
  const opensReview = !working && !loading && !gate;
  const statusText = <><span className="review-bar__glyph" aria-hidden="true">{glyph ?? <span className="review-bar__live" />}</span><span className="u-truncate">{working ? <><RunProgress info={run.info} /> · </> : null}{line}{extra}</span></>;
  const title = working ? `${run.info.provider && !profile(run.info.provider)?.scripted ? agentName(run.info) : "AI"} is working` : (run.info.summary ?? "Suggestion ready");

  return (
    <div className="review-bar" data-overlay data-state={working ? "working" : "review"} data-theme={theme} role="region" aria-label="AI suggestion" aria-live="polite">
      <div className="review-bar__identity">
        <span className="pixel-companion" aria-hidden="true" />
        <div className="review-bar__text">
          <span className="review-bar__title u-truncate" title={working ? run.info.prompt : (run.info.summary ?? run.info.prompt)}>{title}</span>
          {opensReview ? (
            <button type="button" className="review-bar__meta" data-tone={attention ? "attention" : undefined} title={detail ?? "Open Review"}
              onClick={() => { useEditor.getState().setReviewRun(run.info.runId); useEditor.getState().setReviewPanel(true); }}>
              {statusText}
              <IconChevronRight className="review-bar__chevron" aria-hidden="true" />
            </button>
          ) : (
            <span className="review-bar__meta" data-tone={gate || attention ? "attention" : undefined} title={detail}>{statusText}</span>
          )}
        </div>
      </div>
      <div className="review-bar__controls">
      {!working && pending.length > 1 && <RunPicker runs={pending} selected={run.info.runId} />}
      {!working && preview ? <BeforeAfter /> : null}
      <span className="review-bar__actions">
        {/* C-01 777:1: "Discuss" with its glyph while there is room; a narrow canvas keeps the glyph (the
            label stays as its accessible name). */}
        {sessionId ? (
          <Button variant="ghost" className="review-bar__discuss" icon={<IconThread />} title="Discuss in chat" onClick={() => openSession(sessionId)}>
            <span className="review-bar__discuss-label">Discuss</span>
          </Button>
        ) : null}
        <RunActions run={run} changes={count} check={check} />
      </span>
      </div>
    </div>
  );
}
