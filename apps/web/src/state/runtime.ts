import type { AiStatus, RuntimeConfig, SessionInfo } from "../api/types";

export type ModelPreference = { model: string; effort?: string };
export interface RuntimePreferences {
  /** Legacy browser preference, used only if it still exists in this runtime's catalog. */
  aiModel: string;
  defaultProvider: string | null;
  providerModels: Record<string, string>;
  providerEfforts: Record<string, string | undefined>;
  sessionProviders: Record<string, string>;
  sessionModels: Record<string, Record<string, ModelPreference>>;
}

/** Browser preferences are a bounded cache. Older sessions still have their portable run metadata. */
export function updateRuntime(s: RuntimePreferences, key: string, provider: string, preference?: ModelPreference) {
  const sessionProviders = { ...s.sessionProviders };
  const sessionModels = { ...s.sessionModels };
  delete sessionProviders[key];
  sessionProviders[key] = provider;
  if (preference) sessionModels[key] = { ...sessionModels[key], [provider]: preference };
  for (const id of Object.keys(sessionProviders).slice(0, -256)) {
    delete sessionProviders[id];
    delete sessionModels[id];
  }
  return { sessionProviders, sessionModels };
}

import { profile, preferred, providerName } from "../adapters";
export { providerName, isMetered as metered } from "../adapters";

export const providerKey = (session: string | null, file: string | null) => session ?? `draft:${file}`;

// Preserve a literal model ID named "default" separately from the workspace default.
const pickerModel = (id: string) => id === "default" ? "@default" : id;

export function defaultModelLabel(status?: AiStatus) {
  const p = profile(status?.provider);
  if (p?.scripted) return "Scripted replies";
  if (status?.defaultModel && (status.defaultModel === p?.nativeDefault || status.runtime?.nativeDefault)) {
    return "Configured by " + (status.runtime?.label ?? providerName(status.provider));
  }
  return status?.resolvedDefaultModel || status?.defaultModel || "Configured by your workspace";
}

export function modelOptions(status?: AiStatus) {
  const catalog = status?.available ? status.modelChoices ?? {} : {};
  return [
    {
      value: "default", label: "Server default",
      hint: defaultModelLabel(status),
    },
    ...Object.entries(catalog).map(([id, label]) => ({
      value: pickerModel(id), label,
      hint: status?.modelImages?.[id] === false ? `${id} · text only` : status?.modelResolutions?.[id] || id,
    })),
  ];
}

export function selectedModel(preference: string, status?: AiStatus): string {
  return modelOptions(status).some((option) => option.value === preference) ? preference : "default";
}

type History = Pick<SessionInfo, "id" | "lastProvider" | "lastModel" | "lastEffort">;

/** Both picker and submission use this resolution. A failed health check or a removed
 * catalog entry never silently redirects the request to another agent or model. */
export function runtimeChoice(app: RuntimePreferences, status?: AiStatus, key?: string, history?: History) {
  const registry = status?.runtimes && Object.keys(status.runtimes).length ? status.runtimes : undefined;
  const single = status?.provider ?? undefined;
  const last = key && history?.id === key && history.lastProvider && history.lastProvider !== "external" && !profile(history.lastProvider)?.scripted ? history : undefined;
  const pinned = (key && app.sessionProviders[key]) || last?.lastProvider;
  const initial = preferred(status);
  // Respect unavailable pins and never redirect a session to a different account.
  const provider = pinned ?? (registry || (single && !profile(single)?.scripted) ? app.defaultProvider ?? initial : undefined);
  // Discovery omits the registry for one installed runtime. Still offer a picker
  // when it needs explicit selection or a previously chosen runtime disappeared.
  const configured = registry ?? (single && status && (!initial || (provider && provider !== single)) ? { [single]: status } : undefined);
  const runtime = configured ? (provider ? configured[provider] : undefined) : status;
  const previous = last && last.lastProvider === provider && last.lastModel
    ? { model: last.lastModel === runtime?.defaultModel && !runtime.modelChoices?.[last.lastModel] ? "default" : pickerModel(last.lastModel), effort: last.lastEffort }
    : undefined;
  const choice = (key && provider && app.sessionModels[key]?.[provider]) || previous;
  const model = choice?.model ?? (provider && app.providerModels[provider]) ?? selectedModel(app.aiModel, runtime);
  const effort = choice ? choice.effort : provider ? app.providerEfforts[provider] : undefined;
  const id = model === "@default" ? "default" : model;
  const alias = model === "default" ? runtime?.defaultModel || id : id;
  const resolved = (model === "default" ? runtime?.resolvedDefaultModel : runtime?.modelResolutions?.[alias]) || alias;
  const efforts = model === "default" && (runtime?.runtime?.pinResolved ?? profile(provider)?.pinResolved) && resolved === runtime?.defaultModel
    ? [...new Set(Object.values(runtime?.modelEfforts ?? {}).flat())]
    : runtime?.modelEfforts?.[alias] ?? runtime?.modelEfforts?.[resolved] ?? [];
  const images = runtime?.modelImages?.[alias] ?? runtime?.modelImages?.[resolved];
  const issue = configured && !provider ? "Choose an agent." : !runtime?.available
    ? runtime?.message || (provider ? `${providerName(provider)} unavailable. Choose an available agent.` : "Waiting for an available agent.")
    : provider && model !== selectedModel(model, runtime) ? `${model} is unavailable. Choose another model.`
    : effort && !efforts.includes(effort) ? `${effort} reasoning is unavailable. Choose another effort.`
    : null;
  const request: RuntimeConfig = {
    ...(provider ? { provider } : {}),
    ...(model !== "default" ? { model: id } : {}),
    ...(effort ? { effort } : {}),
  };
  return { provider, runtime, model, configured, efforts, effort, images, request, issue };
}
