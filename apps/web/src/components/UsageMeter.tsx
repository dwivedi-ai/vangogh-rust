import type { AiStatus, UsageWarning } from "@vangogh/engine";
import { providerName } from "../state/app";

interface UsageRow {
  key: string;
  label: string;
  /** 0–100, of the window used. */
  percent: number;
  tone: "normal" | "warning" | "danger";
}

const LABELS: Record<string, string> = { fiveHour: "5-hour", sevenDay: "7-day" };
const ORDER = ["fiveHour", "sevenDay"];

/** `sevenDayOpus` → "7-day Opus"; unknown windows are spelled out from their camelCase name. */
function labelOf(key: string): string {
  for (const base of ORDER) {
    if (key === base) return LABELS[base]!;
    if (key.startsWith(base)) return `${LABELS[base]} ${labelOf(key.slice(base.length))}`;
  }
  const words = key.replace(/([a-z0-9])([A-Z])/g, "$1 $2");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** The windows to show, the five-hour and seven-day ones first; the rest in name order. */
export function usageRows(usage: Record<string, number> | undefined | null): UsageRow[] {
  if (!usage) return [];
  const rank = (k: string) => {
    const i = ORDER.findIndex((b) => k === b);
    return i >= 0 ? i : ORDER.length;
  };
  return Object.entries(usage)
    .filter(([, v]) => Number.isFinite(v))
    .sort(([a], [b]) => rank(a) - rank(b) || a.localeCompare(b))
    .map(([key, v]) => {
      const value = Math.min(1, Math.max(0, v));
      const percent = Math.round(value * 100);
      return { key, label: labelOf(key), percent, tone: value >= 0.9 ? "danger" : value >= 0.75 ? "warning" : "normal" };
    });
}

/** One usage window as an accessible meter (also in the composer's Next request popover). */
export function UsageBar({ row }: { row: UsageRow }) {
  return (
    <span
      className="usage-meter__bar"
      role="meter"
      aria-label={`${row.label} usage`}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={row.percent}
      aria-valuetext={`${row.percent}% used`}
      data-tone={row.tone}
    >
      <span className="usage-meter__fill" style={{ width: `${row.percent}%` }} />
    </span>
  );
}

function resetLabel(seconds?: number) {
  if (!seconds) return null;
  const date = new Date(seconds * 1000);
  if (!Number.isFinite(date.getTime())) return null;
  return `Resets ${date.toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" })}`;
}

export function UsageMeter({ usage, connected = false, agent = "Agent", resets }: {
  usage: AiStatus["usage"] | null | undefined; connected?: boolean; agent?: string; resets?: AiStatus["usageResets"];
}) {
  const rows = usageRows(usage);
  if (!rows.length && !connected) return null;
  return (
    <div className="usage-meter" role="group" aria-label={`${agent} usage`}>
      <span className="usage-meter__title">{agent} usage</span>
      {!rows.length && <span className="usage-meter__pending">No usage limits reported by this agent.</span>}
      {rows.map((r) => (
        <div key={r.key} className="usage-meter__row">
          <span className="usage-meter__label">{r.label}</span>
          <UsageBar row={r} />
          <span className="usage-meter__pct u-num" data-tone={r.tone}>{r.percent}%</span>
          {resets?.[r.key] && <span className="usage-meter__reset u-muted">{resetLabel(resets[r.key])}</span>}
        </div>
      ))}
    </div>
  );
}

export function RuntimeUsage({ runtime }: { runtime: AiStatus }) {
  const agent = providerName(runtime.provider);
  const warning = usageWarningText(runtime.usageWarning, undefined, agent);
  return <>
    <UsageMeter agent={agent} usage={runtime.usage} connected={runtime.available && !runtime.checking} resets={runtime.usageResets} />
    {warning && <div className="status-card__note">{warning}</div>}
  </>;
}

export function usageWarningText(w: UsageWarning | null | undefined, locale?: string, agent = "Agent"): string | null {
  if (!w?.limit) return null;
  const limit = labelOf(w.limit);
  const name = /^[0-9]/.test(limit) ? limit : limit.charAt(0).toLowerCase() + limit.slice(1);
  const used = w.utilization != null && Number.isFinite(w.utilization) ? ` (${Math.round(Math.min(1, Math.max(0, w.utilization)) * 100)}% used)` : "";
  const at = w.resetsAt ? new Date(w.resetsAt) : null;
  const resets =
    at && !Number.isNaN(at.getTime())
      ? ` · resets ${at.toLocaleString(locale, { weekday: "short", month: "short", day: "numeric", hour: "numeric", minute: "2-digit" })}`
      : "";
  return `${agent} reports you're approaching your ${name} limit${used}${resets}`;
}
