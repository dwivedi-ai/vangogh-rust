import type { ReactNode } from "react";

export type RunState = "running" | "review" | "applied" | "failed" | "idle";

const STATE_LABEL: Record<RunState, string> = {
  running: "Running",
  review: "Needs review",
  applied: "Applied",
  failed: "Failed",
  idle: "Idle",
};

export const StatusDot = ({ state, label }: { state: RunState; label?: string }) => (
  <span className="bui-dot" data-state={state} role="img" aria-label={label ?? STATE_LABEL[state]} />
);

type BadgeTone = "neutral" | "accent" | "warning" | "success" | "danger" | "scope";

export const Badge = ({ tone = "neutral", icon, children }: { tone?: BadgeTone; icon?: ReactNode; children: ReactNode }) => (
  <span className="bui-badge" data-tone={tone}>
    {icon}
    {children}
  </span>
);
