import { Button, Field, Input, Select } from "@vangogh/ui";
import { useId, useRef, useState } from "react";
import { api, type AiStatus } from "../api";
import { errorMessage } from "../api/queries";

import { profile } from "../adapters";

/** A credential is never a query, mutation variable, persisted preference or chat attachment. */
export function MeteredSettings({ runtime, refresh }: {
  runtime: AiStatus;
  refresh: () => Promise<unknown>;
}) {
  const id = useId();
  const field = useRef<HTMLInputElement>(null);
  const options = profile(runtime.provider)?.billing;
  const [source, setSource] = useState(options?.keySource ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const provider = runtime.provider;
  const current = runtime.billing?.source;
  const temporary = !!options && source === options.temporarySource;

  function clear() {
    if (field.current) field.current.value = "";
    setError("");
  }

  async function change(enable: boolean) {
    if (busy || !provider) return;
    const consoleKey = enable && temporary ? field.current?.value.trim() : undefined;
    clear();
    const invalid = enable && temporary && options?.validate(consoleKey ?? "");
    if (invalid) {
      setError(invalid);
      return;
    }
    const account = options ? temporary ? options.keySource : source : runtime.auth;
    if (enable && !account) {
      setError("Check the installed agent’s sign-in first.");
      return;
    }
    setBusy(true);
    try {
      await api.configureBilling(provider, {
        source: enable ? account ?? null : null,
        allowMetered: enable,
        ...(consoleKey ? { consoleKey } : {}),
      });
      await refresh();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <details onToggle={event => { if (!event.currentTarget.open) clear(); }}>
      <summary>{current ? "Manage metered access" : "Connect a metered account"}</summary>
      <div className="agent-billing">
        {current && <span>Metered access enabled through {current}.</span>}
        {options && <Select ariaLabel="Billing source" value={source} options={options.sources} onChange={v => {
          clear();
          setSource(v);
        }} />}
        {temporary && <>
          <Field htmlFor={id} label={options!.keyLabel}>
            <Input id={id} ref={field} type="password" autoComplete="off" spellCheck={false}
              maxLength={1024} disabled={busy} />
          </Field>
          {options!.help}
        </>}
        <span>Future requests in all tabs can incur charges on this account. Connecting checks the configuration without sending a prompt.
          After restart, your original server settings apply.</span>
        <div className="agent-login">
          {(options || !current) && <Button size="sm" variant="secondary" disabled={busy} onClick={() => void change(true)}>
            Allow metered requests
          </Button>}
          {current && <Button size="sm" variant="secondary" disabled={busy} onClick={() => void change(false)}>
            Disconnect metered account
          </Button>}
        </div>
        {busy && <span role="status">Checking configuration…</span>}
        {error && <span role="alert">{error}</span>}
      </div>
    </details>
  );
}
