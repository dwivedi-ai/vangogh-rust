import { providerName } from "./index";
import { bridge } from "./claude";
import { claudeRequest } from "./claudeRequests";
import { local } from "./codex";
import { codexRequest } from "./codexRequests";
import { emptyDecisions, type RequestView } from "./requestTypes";
export type { RequestIcon } from "./requestTypes";
export { answersFor, formReply, questionsFor, type Question } from "./questionRequests";

// A method name has meaning only within its owning runtime's protocol.
const presenters = new Map([[local.id, codexRequest], [bridge.id, claudeRequest]]);

export function requestView(method: string, params: unknown, provider: string | null | undefined): RequestView {
  const present = provider ? presenters.get(provider) : undefined;
  return present?.(method, params, providerName(provider)) ?? {
    ...emptyDecisions("review"),
    icon: "unknown", title: "Unrecognized request", literal: method,
    consequence: "The target, effect and duration are unknown. Inspect the request before replying.",
    form: "custom",
  };
}
