import { Select } from "@vangogh/ui";
import { createContext, useContext } from "react";
import type { SessionInfo } from "../api";
import { useAiStatus } from "../api/queries";
import { metered, modelOptions, providerName, runtimeChoice, useApp } from "../state/app";

/** Reuse the editor's existing project session list. No transcript fetch is needed. */
export const RuntimeHistory = createContext<readonly SessionInfo[] | undefined>(undefined);

type PickerProps = { sessionKey?: string; initialKey?: string; compact?: boolean; labeled?: boolean };

export function useRuntimeChoice(sessionKey?: string, initialKey?: string) {
  const { data, error } = useAiStatus();
  const history = useContext(RuntimeHistory);
  const sessionProviders = useApp((s) => s.sessionProviders);
  const sessionModels = useApp((s) => s.sessionModels);
  const defaultProvider = useApp((s) => s.defaultProvider);
  const providerModels = useApp((s) => s.providerModels);
  const providerEfforts = useApp((s) => s.providerEfforts);
  const aiModel = useApp((s) => s.aiModel);
  const key = sessionKey && initialKey && !sessionProviders[sessionKey] ? initialKey : sessionKey;
  const prior = history?.find((s) => s.id === key);
  const choice = runtimeChoice({ sessionProviders, sessionModels, defaultProvider, providerModels, providerEfforts, aiModel },
    data, key, prior);
  if (history && key && !key.includes(":") && !sessionProviders[key] && !prior) {
    return { ...choice, provider: undefined, runtime: undefined, request: {}, issue: "Choose an agent or wait for the conversation to load." };
  }
  return error ? { ...choice, issue: error.message } : choice;
}

export function ProviderSelect({ sessionKey, initialKey }: PickerProps) {
  const { configured, provider } = useRuntimeChoice(sessionKey, initialKey);
  const setProvider = useApp((s) => s.setProvider);
  if (!configured) return null;
  const options = Object.entries(configured).map(([id, runtime]) => ({
    value: id,
    label: runtime.runtime?.label ?? providerName(id),
    hint: runtime.available ? metered(runtime) ? "Ready · separately billed" : "Ready" : runtime.message || "Unavailable",
    disabled: !runtime.available,
  }));
  if (!provider) options.unshift({ value: "", label: "Choose agent", hint: "Select an available agent", disabled: true });
  if (provider && !configured[provider]) options.unshift({ value: provider, label: providerName(provider), hint: "Unavailable", disabled: true });
  return (
    <Select
      leading={<span className="provider-mark" data-provider={provider} aria-hidden />}
      ariaLabel={sessionKey ? "Agent for next request" : "Default agent"}
      variant={sessionKey ? "chip" : "field"}
      align={sessionKey ? "end" : "start"}
      menuClassName="model-menu"
      value={provider ?? ""}
      options={options}
      onChange={(value) => setProvider(value, sessionKey)}
    />
  );
}

export function ModelSelect({ compact = false, labeled, sessionKey, initialKey }: PickerProps) {
  const { runtime, model, provider } = useRuntimeChoice(sessionKey, initialKey);
  const setModel = useApp((s) => s.setModel);
  if (!provider || !runtime?.available) return null;
  const options = modelOptions(runtime);
  return (
    <Select
      leading={labeled && <span className="u-muted">Model</span>}
      ariaLabel="Model"
      menuClassName="model-menu"
      variant={compact ? "chip" : "field"}
      align={compact ? "end" : "start"}
      value={model}
      options={options}
      onChange={(value) => setModel(provider, { model: value }, sessionKey)}
    />
  );
}

export function EffortSelect({ compact = false, labeled, sessionKey, initialKey }: PickerProps) {
  const { runtime, provider, model, efforts, effort } = useRuntimeChoice(sessionKey, initialKey);
  const setModel = useApp((s) => s.setModel);
  if (!provider || !runtime?.available || (!efforts.length && !effort)) return null;
  return (
    <Select
      leading={labeled && <span className="u-muted">Reasoning</span>}
      ariaLabel="Reasoning effort"
      menuClassName="model-menu"
      variant={compact ? "chip" : "field"}
      align={compact ? "end" : "start"}
      value={effort ?? ""}
      options={[
        { value: "", label: "Auto", hint: "Use the agent’s configured reasoning" },
        ...efforts.map((value) => ({ value, label: value.charAt(0).toUpperCase() + value.slice(1) })),
      ]}
      onChange={(value) => setModel(provider, { model, effort: value || undefined }, sessionKey)}
    />
  );
}

export function RuntimePicker(props: PickerProps) {
  return <>
    <ProviderSelect {...props} />
    <ModelSelect {...props} compact />
    <EffortSelect {...props} compact />
  </>;
}
