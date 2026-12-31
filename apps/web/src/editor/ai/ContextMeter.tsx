import type { ContextUse } from "@vangogh/engine";
import { Button, IconButton, Tooltip } from "@vangogh/ui";
import { IconClose, IconContext, IconFollowUp } from "@vangogh/ui/icons";
import { useState } from "react";

/*
 * A session’s context-window use, as of its latest run's last reply: the whole
 * prompt that reply's request carried plus the reply, against the model's context window
 * (`SessionInfo.context`, measured by the server — crates/vangogh-ai/src/context_use.rs). Shown in
 * the open session's header; from CONTEXT_SUGGEST_AT the meter turns red (no amber step), the
 * session view suggests continuing in a new session, and the session list shows the number.
 */

/** From this share of the window on, the session suggests a new one (and the list shows it). */
const CONTEXT_SUGGEST_AT = 0.85;

/** A non-breaking space between a number and its "%". */
const NB = " ";

interface ContextView {
  /** Used, 0–100 (rounded). */
  percent: number;
  /** Left, 0–100. */
  left: number;
  /** "84k" of "200k". */
  used: string;
  window: string;
  /** At or past CONTEXT_SUGGEST_AT. */
  full: boolean;
  /** The tooltip: "84,123 of 200,000 tokens · 42 % used, 58 % left", then how to read it. */
  detail: string;
  note: string;
}

/** 950 → "950", 84_123 → "84k", 1_000_000 → "1M", 1_250_000 → "1.3M". */
export function compactTokens(n: number): string {
  if (n >= 1_000_000) return `${+(n / 1_000_000).toFixed(n % 1_000_000 === 0 ? 0 : 1)}M`;
  if (n >= 1_000) return `${Math.round(n / 1_000)}k`;
  return `${Math.max(0, Math.round(n))}`;
}

/** What to show for a session's context use; null while it's unknown. */
export function contextView(ctx: ContextUse | null | undefined): ContextView | null {
  if (!ctx || !(ctx.window > 0) || !(ctx.tokens >= 0)) return null;
  const share = Math.min(1, ctx.tokens / ctx.window);
  const percent = Math.round(share * 100);
  const used = compactTokens(ctx.tokens);
  const window = compactTokens(ctx.window);
  const assumed = ctx.windowSource === "table" ? ` The window size is vanGogh's default for ${ctx.model ?? "this model"}; the provider didn't report one.` : "";
  return {
    percent,
    left: 100 - percent,
    used,
    window,
    full: share >= CONTEXT_SUGGEST_AT,
    detail: `${ctx.tokens.toLocaleString("en-US")} of ${ctx.window.toLocaleString("en-US")} tokens · ${percent}${NB}% used, ${100 - percent}${NB}% left`,
    note: `As of the last reply. Long conversations get compacted automatically, so this can go down.${assumed}`,
  };
}

/** Show only measured usage. Older sessions may have no context telemetry. Compact, in the
 * session header (A-08): bar and share; the tooltip carries the full accounting. */
export function ContextMeter({ context }: { context: ContextUse | null | undefined }) {
  const v = contextView(context);
  if (!v) return null;
  return (
    <Tooltip
      side="bottom"
      content={
        <span className="ctx-tip">
          <span>Context window · {v.used} / {v.window}</span>
          <span>{v.detail}</span>
          <span className="u-muted">{v.note}</span>
        </span>
      }
    >
      <div
        className="ctx-meter"
        role="meter"
        aria-label="Context window"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={v.percent}
        aria-valuetext={`${v.percent}% used, ${v.left}% left`}
        data-full={v.full || undefined}
        tabIndex={0}
      >
        <span className="ctx-meter__bar" aria-hidden="true">
          <span className="ctx-meter__fill" style={{ width: `${v.percent}%` }} />
        </span>
        <span className="ctx-meter__value u-num">
          <span className="ctx-meter__pct">
            {v.percent}
            {NB}%
          </span>
        </span>
      </div>
    </Tooltip>
  );
}

/** Sessions whose suggestion was dismissed (for as long as the page is open). */
const dismissed = new Set<string>();

/**
 * Above CONTEXT_SUGGEST_AT (where the meter turns red): a hint to continue in a new session,
 * dismissible per session, never a question (HANDOFF § User decisions). `onContinue` starts
 * "Continue in new session" (the handoff card).
 */
export function ContextSuggestion({ sessionId, context, onContinue }: { sessionId: string | null; context: ContextUse | null | undefined; onContinue: () => void }) {
  const [, rerender] = useState(0);
  const v = contextView(context);
  if (!sessionId || !v?.full || dismissed.has(sessionId)) return null;
  return (
    <div className="ai-note ctx-note" data-tone="context" role="status">
      <IconContext />
      <div className="ctx-note__body">
        <span>
          <b>
            This conversation's context is {v.percent}
            {NB}% full.
          </b>{" "}
          Continue in a new session to keep answers sharp.
        </span>
        <Button size="sm" variant="secondary" icon={<IconFollowUp />} onClick={onContinue}>
          Continue in new session
        </Button>
      </div>
      <IconButton
        className="ctx-note__close"
        label="Dismiss"
        icon={<IconClose />}
        size="sm"
        onClick={() => {
          dismissed.add(sessionId);
          rerender((n) => n + 1);
        }}
      />
    </div>
  );
}

/** Test hook: forget dismissals. */
export function resetContextSuggestions() {
  dismissed.clear();
}

/** The share in the session list ("87 %"), only once it's worth knowing (CONTEXT_SUGGEST_AT). */
export function ContextBadge({ context }: { context: ContextUse | null | undefined }) {
  const v = contextView(context);
  if (!v?.full) return null;
  return (
    <span className="sess-row__ctx u-num" title={`Context ${v.percent}% full as of the last reply`}>
      {v.percent}
      {NB}% context
    </span>
  );
}
