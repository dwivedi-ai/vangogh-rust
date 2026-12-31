import { toast } from "@vangogh/ui";
import { IconCheck, IconClose, IconInfo, IconRectangle } from "@vangogh/ui/icons";
import { useEffect, useId, useState, type ReactNode } from "react";
import { api, type LensRun } from "../../api";
import { queryClient } from "../../api/client";
import { errorMessage } from "../../api/queries";
import { dismissRun, isActive, lineParts, SETTLE_MS, upsertRun, useLensWatch } from "../../lib/lens";
import { plural } from "../../lib/text";
import { useApp } from "../../state/app";

/*
 * A Lens run in the status line (messages.ts): one calm line with what it is doing, in the
 * server's words (docs/research/lens-open-anything §1.6), a ring that fills as screens land,
 * "Details" with the exact commands and the last log lines, and Cancel while it works. When it
 * needs an address it asks for one in place; a failure says what failed and the next step; a
 * finished run says the result, then steps back.
 */

/** The line's text with its `commands` in mono. */
export function LineText({ line }: { line: string }) {
  return (
    <>
      {lineParts(line).map((p, i) =>
        p.mono ? (
          <code key={i} className="u-mono lens-cmd">
            {p.text}
          </code>
        ) : (
          <span key={i}>{p.text}</span>
        ),
      )}
    </>
  );
}

/** Screens done of the total, as a still ring (empty until the total is known). */
function ProgressRing({ run }: { run: LensRun }) {
  const { done, total } = run.screens;
  const part = total ? Math.min(1, done / total) : 0;
  return (
    <svg className="status-line__ring lens-ring" viewBox="0 0 16 16" role="img" aria-label={total ? `${done} of ${total} screens` : "Screens not known yet"}>
      <circle cx="8" cy="8" r="6" className="status-line__track" />
      {part > 0 ? <circle cx="8" cy="8" r="6" pathLength={1} className="lens-ring__done" style={{ strokeDasharray: `${part} 1` }} /> : null}
    </svg>
  );
}

const SHAPES: Partial<Record<LensRun["status"], ReactNode>> = {
  done: <IconCheck />,
  failed: <IconRectangle className="status-line__stop" />,
  needsUrl: <IconInfo />,
  cancelled: <IconInfo />,
};

/** Lines longer than this (characters) wrap onto a second row instead of being cut off. */
const WIDE_AFTER = 72;

const TONE: Record<LensRun["status"], string> = {
  probing: "info",
  starting: "info",
  capturing: "info",
  needsUrl: "ask",
  done: "done",
  failed: "failed",
  cancelled: "undone",
};

async function act(what: string, fn: () => Promise<LensRun>): Promise<boolean> {
  try {
    upsertRun(queryClient, await fn());
    return true;
  } catch (err) {
    toast({ tone: "danger", title: what, description: errorMessage(err) });
    return false;
  }
}

function UrlAnswer({ run }: { run: LensRun }) {
  const [url, setUrl] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const id = useId();
  const submit = async () => {
    const u = url.trim();
    if (!/^https?:\/\/[^/\s]+/i.test(u)) return setError("Enter an address starting with http:// or https://.");
    setBusy(true);
    const ok = await act("Couldn't capture from that address", () => api.lensRunUrl(run.id, u));
    setBusy(false);
    if (ok) setUrl("");
  };
  return (
    <form
      className="lens-url"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <input
        id={id}
        className="lens-url__input u-mono"
        aria-label="Address where it runs"
        aria-invalid={!!error || undefined}
        aria-describedby={error ? `${id}-error` : undefined}
        placeholder="http://localhost:3000"
        inputMode="url"
        spellCheck={false}
        value={url}
        onChange={(e) => {
          setUrl(e.target.value);
          setError(null);
        }}
      />
      <button type="submit" className="status-line__action" disabled={busy || !url.trim()}>
        Capture
      </button>
      {error ? (
        <span id={`${id}-error`} className="lens-url__error" role="alert">
          {error}
        </span>
      ) : null}
    </form>
  );
}

function Details({ run, id }: { run: LensRun; id: string }) {
  const { done, total } = run.screens;
  const failed = run.routes.filter((r) => r.state === "failed" || r.state === "notReached");
  return (
    <div className="lens-details" id={id} role="region" aria-label="Details">
      <div className="lens-details__head">
        <span className="u-num">{total ? `${done} of ${plural(total, "screen")}` : done ? plural(done, "screen") : "No screens yet"}</span>
        {"path" in run.source ? <span className="u-mono u-truncate" title={run.source.path}>{run.source.path}</span> : <span className="u-mono u-truncate">{run.source.url}</span>}
      </div>
      {failed.length ? (
        <ul className="lens-details__routes">
          {failed.map((r) => (
            <li key={r.path}>
              <code className="u-mono">{r.path}</code> {r.state === "notReached" ? "not reached" : `failed${r.error ? `: ${r.error}` : ""}`}
            </li>
          ))}
        </ul>
      ) : null}
      {run.details.length ? (
        <pre className="lens-details__log u-mono">{run.details.join("\n")}</pre>
      ) : (
        <p className="lens-details__empty">Nothing has run yet.</p>
      )}
    </div>
  );
}

export function LensLine({ run }: { run: LensRun }) {
  const [open, setOpen] = useState(false);
  const watched = useLensWatch((s) => s.watched.has(run.id));
  const detailsId = useId();
  const active = isActive(run);
  const settles = run.status === "done" || run.status === "cancelled";

  // A finished run says its result, then steps back.
  useEffect(() => {
    if (!settles || !watched || open) return;
    const t = setTimeout(() => dismissRun(run.id), SETTLE_MS);
    return () => clearTimeout(t);
  }, [settles, watched, open, run.id]);

  const shape = active && run.status !== "needsUrl" ? <ProgressRing run={run} /> : <span className="status-line__shape" aria-hidden="true">{SHAPES[run.status]}</span>;
  return (
    <div className="lens-line" data-overlay>
      {open ? <Details run={run} id={detailsId} /> : null}
      <div className="status-line" role="status" aria-live="polite" data-tone={TONE[run.status]} data-lens={run.status} data-wide={run.status === "needsUrl" || run.status === "failed" || run.line.length > WIDE_AFTER || undefined}>
        {shape}
        <span className="status-line__text u-truncate" title={run.line.replace(/`/g, "")}>
          <LineText line={run.line} />
        </span>
        {run.status === "needsUrl" ? <UrlAnswer run={run} /> : null}
        {run.status === "needsUrl" && "path" in run.source ? (
          <button type="button" className="status-line__action" onClick={() => useApp.getState().openCodebase({ path: (run.source as { path: string }).path })}>
            Choose a folder
          </button>
        ) : null}
        <button type="button" className="status-line__action" aria-expanded={open} aria-controls={open ? detailsId : undefined} onClick={() => setOpen(!open)}>
          Details
        </button>
        {active ? (
          <button type="button" className="status-line__action" onClick={() => void act("Couldn't stop the capture", () => api.cancelLensRun(run.id))}>
            Cancel
          </button>
        ) : (
          <button type="button" className="status-line__action status-line__close" aria-label="Dismiss" onClick={() => dismissRun(run.id)}>
            <IconClose />
          </button>
        )}
      </div>
    </div>
  );
}
