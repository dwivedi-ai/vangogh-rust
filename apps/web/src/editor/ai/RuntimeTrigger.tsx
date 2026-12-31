import { profile } from "../../adapters";
import { Popover, PopoverClose, PopoverContent, PopoverTrigger, Button, Tooltip } from "@vangogh/ui";
import { IconCheck, IconChevronDown, IconChevronLeft, IconChevronRight, IconClose } from "@vangogh/ui/icons";
import { useState, type ReactNode } from "react";
import { create } from "zustand";
import type { AiStatus } from "../../api";
import { useAiStatus, useSession } from "../../api/queries";
import { useRuntimeChoice } from "../../components/ModelSelect";
import { UsageBar, usageRows } from "../../components/UsageMeter";
import { navigate } from "../../navigation";
import { metered, modelOptions, providerName, useApp } from "../../state/app";
import { useEditor } from "../store";
import { switchShare, type SwitchShare } from "./switchShare";

/** Which surface's runtime popover is open, so a status-row "Switch" can open it. */
export const useRuntimePopover = create<{ open: string | null; set: (key: string | null) => void }>()((set) => ({
  open: null,
  set: (open) => set({ open }),
}));

type Choice = ReturnType<typeof useRuntimeChoice>;
const capitalize = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

function modelLabel(choice: Pick<Choice, "runtime" | "model">): string {
  const option = modelOptions(choice.runtime).find((o) => o.value === choice.model);
  return choice.model === "default" ? "Default" : option?.label ?? choice.model;
}

/** "<Provider> · <Model> · <Effort>", with paid routes named before the model. */
export function runtimeTitle(choice: Pick<Choice, "provider" | "runtime" | "model" | "effort" | "efforts">): string {
  if (!choice.provider) return "Choose agent";
  const { runtime } = choice;
  return [
    runtime?.runtime?.label ?? providerName(choice.provider),
    metered(runtime) && "Metered",
    modelLabel(choice),
    choice.effort ? capitalize(choice.effort) : choice.efforts.length ? "Auto" : null,
    runtime?.extraUsageEnabled && "Credits on",
  ].filter(Boolean).join(" · ");
}

type Status = { text: string; tone: "ready" | "attention" | "muted"; action?: "sign-in" | "settings" };
/** One provider's availability, as the next-request list reports it. */
export function providerStatus(runtime: AiStatus | undefined): Status {
  if (!runtime) return { text: "Unavailable", tone: "muted", action: "settings" };
  if (runtime.checking && !runtime.available) return { text: "Checking…", tone: "muted" };
  if (runtime.auth === "signed_out") return { text: "Signed out · Sign in", tone: "attention", action: "sign-in" };
  if (!runtime.available) return { text: "Unavailable", tone: "muted", action: "settings" };
  if (metered(runtime)) return { text: "Metered", tone: "attention" };
  return { text: "Ready", tone: "ready" };
}

function resetText(seconds: number | undefined) {
  if (!seconds) return null;
  const at = new Date(seconds * 1000);
  return Number.isFinite(at.getTime()) ? `Resets ${at.toLocaleString(undefined, { weekday: "short", hour: "numeric", minute: "2-digit" })}` : null;
}

const openSettings = () => void navigate({ to: "/settings/$section", params: { section: "ai" } });

/** The compact runtime trigger by Send, and the "Next request" popover it opens. The choice
 * affects the next request only; a running run keeps its worker. */
export function RuntimeTrigger({ sessionKey }: { sessionKey: string }) {
  const choice = useRuntimeChoice(sessionKey);
  const status = useAiStatus().data;
  const demo = profile(status?.provider)?.scripted ? status?.message || "Scripted replies. No model runs." : null;
  const open = useRuntimePopover((s) => s.open === sessionKey);
  const setOpen = useRuntimePopover((s) => s.set);
  const title = runtimeTitle(choice);
  const paid = metered(choice.runtime) || !!choice.runtime?.extraUsageEnabled;
  if (!choice.configured && !choice.provider) {
    // The offline demo has no agent to choose; say what answers, where the runtime would be.
    return demo ? (
      <Tooltip content={demo}>
        <span className="composer__runtime" data-demo tabIndex={0}><span className="u-truncate">{providerName(status?.provider)} · Scripted replies</span></span>
      </Tooltip>
    ) : null;
  }
  return (
    <Popover open={open} onOpenChange={(next) => setOpen(next ? sessionKey : null)}>
      <PopoverTrigger className="composer__runtime" data-paid={paid || undefined} aria-label={`Next request · ${title}`} title={title}>
        <span className="u-truncate">{title}</span><IconChevronDown aria-hidden />
      </PopoverTrigger>
      <PopoverContent className="next-request" side="top" align="start" aria-label="Next request">
        <NextRequest sessionKey={sessionKey} choice={choice} />
      </PopoverContent>
    </Popover>
  );
}

type View = { kind: "main" } | { kind: "model" } | { kind: "effort" } | { kind: "switch"; share: SwitchShare };

function NextRequest({ sessionKey, choice }: { sessionKey: string; choice: Choice }) {
  const [view, setView] = useState<View>({ kind: "main" });
  const { provider, runtime, configured, model, effort, efforts } = choice;
  const setProvider = useApp((s) => s.setProvider);
  const setModel = useApp((s) => s.setModel);
  const projectId = useEditor((s) => s.projectId);
  const sessionId = sessionKey.startsWith("draft:") ? null : sessionKey;
  const history = useSession(projectId ?? undefined, sessionId);
  const agents: [string, AiStatus][] = configured ? Object.entries(configured) : provider && runtime ? [[provider, runtime]] : [];

  const choose = (id: string) => {
    if (id === provider) return;
    const share = switchShare(history.data?.runs ?? [], id, projectId, configured?.[id]?.runtime?.replay);
    if (share) setView({ kind: "switch", share });
    else setProvider(id, sessionKey);
  };

  if (view.kind === "switch") {
    const target = configured?.[view.share.to];
    const to = target?.runtime?.label ?? providerName(view.share.to);
    return (
      <div className="next-request__confirm" role="group" aria-label={`Switch to ${to}?`}>
        <strong>Switch to {to}?</strong>
        <p>{view.share.outcomes
          ? `${to} may get up to five recent outcomes (summaries and layer IDs).`
          : `${to} starts without earlier outcomes from this conversation.`}</p>
        <p className="u-muted">Private notes stay with {providerName(view.share.from)}.</p>
        {metered(target) && <p className="next-request__paid">API usage is billed separately.</p>}
        <div className="next-request__actions">
          <Button variant="ghost" size="sm" onClick={() => setView({ kind: "main" })}>Cancel</Button>
          <Button variant="primary" size="sm" onClick={() => {
            setProvider(view.share.to, sessionKey);
            setView({ kind: "main" });
          }}>Switch to {to}</Button>
        </div>
      </div>
    );
  }

  if (view.kind === "model" && provider && runtime) {
    return (
      <Drill title={`${providerName(provider)} · Model`} back={() => setView({ kind: "main" })}>
        {modelOptions(runtime).map((o) => (
          <Row key={o.value} selected={o.value === model} onClick={() => {
            setModel(provider, { model: o.value }, sessionKey);
            setView({ kind: "main" });
          }} hint={o.value === "default" ? o.hint : runtime.modelImages?.[o.value] === false ? "Text only" : undefined}>
            {o.label}
          </Row>
        ))}
      </Drill>
    );
  }

  if (view.kind === "effort" && provider) {
    return (
      <Drill title={`${modelLabel(choice)} · Effort`} back={() => setView({ kind: "main" })}>
        {["", ...efforts].map((value) => (
          <Row key={value || "auto"} selected={(effort ?? "") === value} hint={value ? undefined : "CLI default"} onClick={() => {
            setModel(provider, { model, effort: value || undefined }, sessionKey);
            setView({ kind: "main" });
          }}>
            {value ? capitalize(value) : "Auto"}
          </Row>
        ))}
      </Drill>
    );
  }

  const usage = runtime?.available ? usageRows(runtime.usage) : [];
  return (
    <>
      <header className="next-request__head">
        <span className="pixel-companion" aria-hidden />
        <strong>Next request</strong>
        <PopoverClose className="next-request__close" aria-label="Close"><IconClose aria-hidden /></PopoverClose>
      </header>
      <div role="group" aria-label="Agent" className="next-request__list">
        {agents.map(([id, agent]) => {
          const status = providerStatus(agent);
          const selected = id === provider;
          const go = !selected && status.action;
          return (
            <Row key={id} selected={selected} tone={status.tone} hint={status.text} more={!!go}
              onClick={() => go === "sign-in" || go === "settings" ? openSettings() : agent.available ? choose(id) : undefined}>
              {agent.runtime?.label ?? providerName(id)}
            </Row>
          );
        })}
      </div>
      {provider && runtime?.available && <div className="next-request__list">
        <Row more hint={modelLabel(choice)} onClick={() => setView({ kind: "model" })}>Model</Row>
        {!!(efforts.length || effort) && <Row more hint={effort ? capitalize(effort) : "Auto"} onClick={() => setView({ kind: "effort" })}>Effort</Row>}
      </div>}
      {usage.length > 0 && <div className="next-request__usage" role="group" aria-label={`${providerName(provider)} usage`}>
        {usage.map((row) => (
          <div key={row.key} data-tone={row.tone}>
            <span>{row.label} · {row.percent}% used</span>
            <span className="u-muted">{resetText(runtime?.usageResets?.[row.key])}</span>
            <UsageBar row={row} />
          </div>
        ))}
      </div>}
    </>
  );
}

function Drill({ title, back, children }: { title: string; back: () => void; children: ReactNode }) {
  return (
    <>
      <header className="next-request__head">
        <button type="button" className="next-request__back" aria-label="Back" onClick={back}><IconChevronLeft aria-hidden /></button>
        <strong className="u-truncate">{title}</strong>
        <PopoverClose className="next-request__close" aria-label="Close"><IconClose aria-hidden /></PopoverClose>
      </header>
      <div role="group" aria-label={title} className="next-request__list">{children}</div>
    </>
  );
}

function Row({ selected, tone, hint, more, onClick, children }: {
  selected?: boolean; tone?: Status["tone"]; hint?: ReactNode; more?: boolean; onClick: () => void; children: ReactNode;
}) {
  return (
    <button type="button" className="next-request__row" aria-pressed={selected} data-tone={tone} onClick={onClick}>
      <span className="u-truncate">{children}</span>
      {hint && <span className="next-request__hint u-truncate">{hint}</span>}
      {selected ? <IconCheck aria-hidden /> : more ? <IconChevronRight aria-hidden /> : null}
    </button>
  );
}
