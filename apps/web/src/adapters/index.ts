import type { AiStatus } from "@vangogh/engine";
import type { ComponentType, ReactNode } from "react";
import { bridge, direct } from "./claude";
import { local } from "./codex";

/** Optional presentation extensions. The catalog, model preferences, steering
 * and status UI also support runtimes with only a server descriptor. */
interface Profile {
  id: string;
  label: string;
  methods?: Record<string, string>;
  login?: { label: string; origin?: string; invalid?: string; pending: string; elsewhere?: string; managed?: boolean };
  billing?: {
    sources: { value: string; label: string }[];
    keySource: string;
    temporarySource: string;
    keyLabel: string;
    help: ReactNode;
    validate: (credential: string) => string | null;
  };
  setup?: ComponentType;
  native?: boolean;
  explicit?: boolean;
  /** Running alone means the operator already selected this adapter at startup. */
  operatorDefault?: boolean;
  preferred?: boolean;
  nativeDefault?: string;
  pinResolved?: boolean;
  steering?: boolean;
  replay?: string;
  scripted?: boolean;
}
const installed: Profile[] = [local, bridge, direct, { id: "demo", label: "Offline demo", scripted: true, replay: "none" }];
export const profile = (id?: string | null) => installed.find(p => p.id === id);
export const providerName = (id?: string | null) => profile(id)?.label ?? (id || "Unknown provider");
/** Who did a run: the runtime, or an outside agent by the name it gave. */
export const agentName = ({ provider, model }: { provider?: string | null; model?: string | null }) =>
  provider === "external" ? model?.replace(/^external:/, "") || "Outside agent" : providerName(provider);
/** Whether a ready runtime bills an account, as its adapter reports. */
export function isMetered(status?: AiStatus) {
  return !!status?.available && status.plan === "metered";
}
export function preferred(status?: AiStatus) {
  const id = status?.provider ?? undefined;
  const registry = status?.runtimes;
  const primary = id ? registry?.[id] ?? status : undefined;
  const p = profile(id);
  if (!(primary?.runtime?.explicitSelection ?? p?.explicit)) return id;
  const choices = Object.keys(registry ?? {});
  // Preserve older single-runtime servers' default unless it is known to be metered.
  if (!choices.length && (p?.operatorDefault || (!primary?.runtime && !isMetered(primary)))) return id;
  if (primary?.available && primary.plan === "personal") return id;
  return choices.find(k => profile(k)?.preferred && !registry?.[k]?.runtime?.explicitSelection && !isMetered(registry?.[k]));
}
export function repeatModel(requested: string | null | undefined, actual: string) {
  return requested && !installed.some(p => p.pinResolved && requested === p.nativeDefault) ? requested : actual;
}
