import { providerName } from "../../adapters";
import { requestView } from "../../adapters/requests";
import type { NativeRequest } from "../../api";

/** One interpretation for the dialog, conversation and attention indicator. */
export function presentRequest(request: NativeRequest, provider: string | null | undefined) {
  const agent = provider ? providerName(provider) : "Agent";
  return { ...request, agent, provider, view: requestView(request.method, request.params, provider) };
}

export type PresentedRequest = ReturnType<typeof presentRequest>;
