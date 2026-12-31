import { profile } from "../adapters";
import { Badge, Button, Skeleton } from "@vangogh/ui";
import { IconCompanion } from "@vangogh/ui/icons";
import { useEffect, useRef, useState } from "react";
import { api, type AiStatus } from "../api";
import { errorMessage, useAiStatus, useRecheckAgent } from "../api/queries";
import { defaultModelLabel, providerName } from "../state/app";
import { EffortSelect, ModelSelect, ProviderSelect, useRuntimeChoice } from "./ModelSelect";
import { MeteredSettings } from "./MeteredSettings";
import { SettingsRow } from "./SettingsRow";
import { RuntimeUsage } from "./UsageMeter";

type Status = ReturnType<typeof useAiStatus>;

/** The installed CLI owns the sign-in and callback. Only an explicit click opens the
 * provider's authorization page. Keep the short-lived URL out of caches and logs. */
function NativeLogin({ status, runtime }: { status: Status; runtime: AiStatus }) {
  const flow = profile(runtime.provider)?.login;
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const { refetch } = status;
  const { loginError, loginPending } = runtime;
  const observed = useRef(loginPending);
  const pending = !!url || !!loginPending;
  useEffect(() => {
    if (!pending || loginError) return;
    const check = setInterval(() => void refetch({ cancelRefetch: false }), 2500);
    const expiry = setTimeout(() => {
      setUrl("");
      setError("Sign-in expired. Start again to get a new link.");
      void refetch();
    }, 300_000);
    return () => {
      clearInterval(check);
      clearTimeout(expiry);
    };
  }, [pending, refetch, loginError]);
  useEffect(() => {
    // A different tab can have cancelled the same native login.
    if (loginError || (observed.current && !loginPending)) setUrl("");
    observed.current = loginPending;
  }, [loginError, loginPending]);

  async function change() {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      if (!runtime.provider || !flow) return;
      if (pending) {
        await api.cancelLogin(runtime.provider);
        setUrl("");
        await refetch();
      } else {
        const login = await api.startLogin(runtime.provider);
        if (flow.origin) {
          const link = login.url && URL.canParse(login.url) ? new URL(login.url) : null;
          if (!link || link.origin !== flow.origin || link.username || link.password) {
            throw new Error(flow.invalid ?? "Invalid sign-in URL.");
          }
          setUrl(link.href);
        }
        void refetch();
      }
    } catch (err) {
      setError(errorMessage(err));
      void refetch();
    } finally {
      setBusy(false);
    }
  }

  return <>
    <div className="agent-login">
      {url && <a href={url} target="_blank" rel="noopener noreferrer">Continue at {new URL(url).hostname}</a>}
      <Button variant="secondary" size="sm" loading={busy} onClick={() => void change()}>
        {pending ? "Cancel sign-in" : flow?.label}
      </Button>
    </div>
    {pending && <span role="status">{url ? flow?.pending : flow?.elsewhere ?? flow?.pending}</span>}
    {(error || loginError) && <span role="alert">{error || loginError}</span>}
  </>;
}

const methods: Record<string, string> = {signed_out:"Signed out",api_key:"API key",apiKey:"API key",third_party:"Cloud provider"};

function AgentCard({ status, runtime }: { status: Status; runtime?: AiStatus }) {
  const id = runtime?.provider;
  const extension = profile(id);
  const Setup = extension?.setup;
  const recheck = useRecheckAgent(id);
  const badge = status.isError ? <Badge tone="danger">Unreachable</Badge>
    : status.isPending || (runtime?.checking && !runtime.available) ? <Skeleton width="var(--ui-size-70)" height="var(--ui-size-16)" />
    : runtime?.available ? extension?.scripted ? null : <Badge tone="success">{runtime.plan === "metered" ? "Configured" : "Ready"}</Badge>
    : <Badge tone="neutral">{id ? "Unavailable" : "Off"}</Badge>;
  const version = runtime?.version;
  const native = extension?.native;
  return (
    <div className="status-card">
      {/* The provider's own mark; the offline demo is the violet companion (P-01 815:400), never a boxed robot. */}
      <div className="status-card__icon">{native ? <span className="provider-mark" data-provider={id} aria-hidden /> : extension?.scripted ? <span className="pixel-companion" aria-hidden /> : <IconCompanion />}</div>
      <div className="status-card__text">
        <div className="status-card__title">{runtime?.runtime?.label ?? (id ? providerName(id) : "AI provider")} {badge}</div>
        <div className="u-muted">{status.isError ? errorMessage(status.error) : runtime?.message || "Checking…"}</div>
        {version && <div className="u-muted">Version {version}</div>}
        {runtime?.auth && <div className="u-muted">Authentication · {extension?.methods?.[runtime.auth] ?? methods[runtime.auth] ?? runtime.auth.replaceAll("_", " ")}</div>}
        {runtime?.auth === "signed_out" && extension?.login && (!extension.login.managed || (version && runtime.billing?.source === null))
          && <NativeLogin status={status} runtime={runtime} />}
        {Setup && <Setup />}
        {runtime?.billing && <MeteredSettings runtime={runtime} refresh={() => status.refetch()} />}
        {runtime && (native || Object.keys(runtime.usage ?? {}).length > 0) && <RuntimeUsage runtime={runtime} />}
        {runtime?.available && !extension?.scripted && <div className="u-muted">Default model · {defaultModelLabel(runtime)}</div>}
        {runtime?.catalogDefaultModel && <div className="u-muted">Catalog default · {runtime.catalogDefaultModel}</div>}
        {runtime?.modelChoices && Object.keys(runtime.modelChoices).length > 0 && <details>
          <summary>Detected models ({Object.keys(runtime.modelChoices).length})</summary>
          {Object.entries(runtime.modelChoices).map(([key, label]) => <div key={key}>
            {label}{key !== label && <> · <code>{key}</code></>}{runtime.modelResolutions?.[key] && ` · ${runtime.modelResolutions[key]}`}{runtime.modelImages?.[key] === false ? " · text only" : ""}
          </div>)}
        </details>}
        {runtime?.modelMessage && <div className="status-card__note">{runtime.modelMessage}</div>}
      </div>
      <Button variant="secondary" size="sm" loading={status.isFetching} onClick={recheck}>
        Check again
      </Button>
    </div>
  );
}

export function AgentSettings() {
  const status = useAiStatus();
  const { runtime, provider, configured, efforts, effort, issue } = useRuntimeChoice();
  const runtimes = Object.values(configured ?? {});
  return <>
    {runtimes.length ? runtimes.map((agent) => <AgentCard key={agent.provider} status={status} runtime={agent} />)
      : <AgentCard status={status} runtime={status.data} />}
    {!!runtimes.length && <SettingsRow label="Default agent" desc="New sessions in this browser use this agent. Existing sessions keep their own choices.">
      <ProviderSelect />
    </SettingsRow>}
    {provider && runtime?.available && <>
      <SettingsRow label="Default model" desc={issue || "Remembered separately for each agent. Switch models in the session header."}>
        <ModelSelect />
      </SettingsRow>
      {!!(efforts.length || effort) && <SettingsRow label="Reasoning effort" desc="Auto uses this agent’s configuration.">
        <EffortSelect />
      </SettingsRow>}
    </>}
  </>;
}
