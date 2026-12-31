import { useNavigate } from "../navigation";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Button, Dialog, DialogContent, Field, Input, Tabs, TabsList, TabsTrigger } from "@vangogh/ui";
import { IconArrowLeft, IconCode, IconFolder, IconTerminal, IconWeb } from "@vangogh/ui/icons";
import { useEffect, useRef, useState } from "react";
import { api, ApiError, type LensOpened, type LensPlan, type LensSource } from "../api";
import { errorMessage, invalidateFiles, useDirListing } from "../api/queries";
import { commandsSentence, staleBuild, upsertRun, watchRun } from "../lib/lens";
import { useApp } from "../state/app";
import { FolderBrowser } from "./FolderBrowser";

/*
 * "Open a codebase…" (S4.10 Slice A; docs/api § Lens): any web project, built or HTML folder, or
 * the address where a site runs becomes a new file with every screen. The probe reads a folder
 * once it is chosen (Enter on its path, Open, or the folder the dialog was opened with; browsing
 * doesn't probe) and says what it found and what opening it will do; it runs nothing. Running a
 * project's code asks once, with the exact commands and the scripts they run by themselves (Lens
 * decision 2); the question has equal-weight answers and none is pre-selected, and a yes covers
 * exactly the plan it was asked about (its `consentKey`).
 */

type Mode = "folder" | "url";
type Step = { kind: "choose" } | { kind: "consent"; plan: LensPlan; again: boolean };

const isAbsolute = (p: string) => p.startsWith("/");
const isHttp = (u: string) => /^https?:\/\/[^/\s]+/i.test(u);

/** One sentence on what opening it does, under the probe line. */
export function planEffect(plan: LensPlan): string {
  if (plan.existing) return "You opened this before. Open shows that file; Capture again makes a new one.";
  const first = plan.rungs[0];
  if (plan.note && !plan.commands.length) return `${plan.note}. ${first === "built" ? "Opening it shows its existing build." : "It will ask for the address where it runs."}`;
  if (first === "ask") return "Nothing here vanGogh can run or serve. It will ask for the address where it runs.";
  if (first === "url") return "Captures every screen it can reach, at desktop, tablet and phone widths.";
  if (!plan.commands.length) return "Runs nothing. Serves the files and captures every screen.";
  return plan.needsConsent ? "Runs its code, in this folder, after you say yes." : "Runs the same commands you allowed before.";
}

function Commands({ commands, fallbackAt }: { commands: readonly string[]; fallbackAt?: number }) {
  return (
    <>
      {commandsSentence(commands, fallbackAt).map((p, i) =>
        p.mono ? (
          <code key={i} className="u-mono lens-cmd">
            {p.text}
          </code>
        ) : (
          <span key={i}>{p.text}</span>
        ),
      )}
    </>
  );
}

export function OpenCodebaseDialog() {
  const { open, source: preset } = useApp((s) => s.codebase);
  const close = useApp((s) => s.closeCodebase);
  const navigate = useNavigate();
  const qc = useQueryClient();
  const [mode, setMode] = useState<Mode>("folder");
  const [browse, setBrowse] = useState<string | undefined>(undefined);
  const [path, setPath] = useState("");
  const typed = useRef(false);
  const [url, setUrl] = useState("");
  const [step, setStep] = useState<Step>({ kind: "choose" });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const urlRef = useRef<HTMLInputElement>(null);
  const questionRef = useRef<HTMLDivElement>(null);
  const listing = useDirListing(browse, open && mode === "folder");

  useEffect(() => {
    if (!open) return;
    const url0 = preset && "url" in preset ? preset.url : "";
    const path0 = preset && "path" in preset ? preset.path : undefined;
    setMode(url0 ? "url" : "folder");
    setUrl(url0);
    typed.current = false;
    setBrowse(path0);
    setPath(path0 ?? "");
    setStep({ kind: "choose" });
    setError(null);
    setBusy(null);
  }, [open, preset]);
  useEffect(() => {
    // The field follows browsing, but a listing that arrives after the person typed doesn't overwrite it.
    if (listing.data && !typed.current) setPath(listing.data.path);
  }, [listing.data]);
  useEffect(() => {
    if (step.kind === "consent") questionRef.current?.focus();
  }, [step]);

  // The folder chosen to open (Enter on its path, Open, or the dialog's preset): only it is probed,
  // never every folder browsed through or every keystroke (a probe reads the whole tree).
  const [probePath, setProbePath] = useState("");
  useEffect(() => {
    if (open) setProbePath(preset && "path" in preset ? preset.path : "");
  }, [open, preset]);
  const probeKey = (src: LensSource) => ["lens", "probe", "url" in src ? src.url : src.path] as const;
  const probe = useQuery({
    queryKey: probeKey({ path: probePath }),
    queryFn: () => api.lensProbe({ path: probePath }),
    enabled: open && mode === "folder" && isAbsolute(probePath),
    retry: false,
    staleTime: 5_000,
  });
  const plan = mode === "folder" && probePath === path.trim() ? probe.data : undefined;

  const source = (): LensSource | string => {
    if (mode === "url") {
      const u = url.trim();
      if (!u) return "Enter the address where it runs.";
      return isHttp(u) ? { url: u } : "Enter an address starting with http:// or https://.";
    }
    const p = path.trim();
    if (!p) return "Choose a folder.";
    return isAbsolute(p) ? { path: p } : "Enter the folder's full path, starting with /.";
  };

  const opened = (res: LensOpened) => {
    if (res.run) {
      upsertRun(qc, res.run);
      watchRun(res.run.id);
    }
    invalidateFiles(qc);
    close();
    void navigate({ to: "/files/$fileId", params: { fileId: res.fileId } });
  };

  /** Open `src`: ask first when it runs code the person hasn't allowed (`consent` answers that question). */
  const start = async (src: LensSource, opts: { again?: boolean; consent?: boolean; consentKey?: string } = {}) => {
    setError(null);
    setBusy(opts.consent === false ? "built" : opts.consent ? "run" : opts.again ? "again" : "open");
    if ("path" in src) setProbePath(src.path);
    try {
      const p = await qc.fetchQuery({ queryKey: probeKey(src), queryFn: () => api.lensProbe(src), staleTime: 5_000, retry: false });
      if (opts.consent === undefined && p.needsConsent && (opts.again || !p.existing)) {
        setStep({ kind: "consent", plan: p, again: !!opts.again });
        return;
      }
      opened(
        await api.lensOpen({
          ...src,
          ...(opts.consent !== undefined ? { consent: opts.consent } : {}),
          ...(opts.consent ? { consentKey: opts.consentKey } : {}),
          ...(opts.again ? { again: true } : {}),
        }),
      );
    } catch (err) {
      if (err instanceof ApiError && err.code === "consent_required") {
        // The commands changed since the probe: ask about the ones it will run now.
        const fresh = (err.data.plan as LensPlan | undefined) ?? (await api.lensProbe(src).catch(() => null));
        if (fresh) {
          qc.setQueryData(probeKey(src), fresh);
          setStep({ kind: "consent", plan: fresh, again: !!opts.again });
          return;
        }
      }
      setStep({ kind: "choose" });
      setError(errorMessage(err));
    } finally {
      setBusy(null);
    }
  };

  const submit = (opts: { again?: boolean } = {}) => {
    const src = source();
    if (typeof src === "string") return setError(src);
    void start(src, opts);
  };

  const useUrlInstead = () => {
    setStep({ kind: "choose" });
    setMode("url");
    setError(null);
    setTimeout(() => urlRef.current?.focus(), 0);
  };

  const consent = step.kind === "consent" ? step : null;
  const built = consent ? staleBuild(consent.plan) : null;
  const probeError = mode === "folder" && probe.isError && probePath === path.trim() ? errorMessage(probe.error) : null;
  const canOpen = mode === "url" ? !!url.trim() : !!path.trim() && !probeError;

  const footer = consent ? (
    <>
      <Button variant="ghost" className="dialog-foot-start" icon={<IconArrowLeft />} disabled={!!busy} onClick={() => setStep({ kind: "choose" })}>
        Back
      </Button>
      {built ? (
        <Button variant="secondary" loading={busy === "built"} disabled={!!busy} onClick={() => void start(consent.plan.source, { again: consent.again, consent: false })}>
          {built}
        </Button>
      ) : null}
      <Button variant="secondary" disabled={!!busy} onClick={useUrlInstead}>
        Use a URL instead
      </Button>
      <Button variant="secondary" loading={busy === "run"} disabled={!!busy} onClick={() => void start(consent.plan.source, { again: consent.again, consent: true, consentKey: consent.plan.consentKey })}>
        Run
      </Button>
    </>
  ) : (
    <>
      {plan?.existing ? (
        <Button variant="ghost" className="dialog-foot-start" loading={busy === "again"} disabled={!!busy} onClick={() => submit({ again: true })}>
          Capture again
        </Button>
      ) : null}
      <Button variant="ghost" onClick={close}>
        Cancel
      </Button>
      <Button variant="primary" loading={busy === "open"} disabled={!canOpen || (!!busy && busy !== "open")} onClick={() => submit()}>
        Open
      </Button>
    </>
  );

  return (
    <Dialog open={open} onOpenChange={(o) => !o && close()}>
      <DialogContent
        title={consent ? "Run project code?" : "Open a codebase"}
        icon={consent ? <IconTerminal /> : <IconCode />}
        iconTone={consent ? "review" : undefined}
        description={consent ? consent.plan.summary : "Capture every screen of a web project, a built or HTML folder, or a running site in a new file. The codebase isn’t changed."}
        width="wide"
        footer={footer}
      >
        {consent ? (
          <div className="lens-consent" ref={questionRef} tabIndex={-1} role="group" aria-label="Run its code?">
            <p className="lens-consent__q dialog-well">
              Opening it runs its code: <Commands commands={consent.plan.commands} fallbackAt={consent.plan.fallbackAt} />. Run it?
            </p>
            {consent.plan.alsoRuns.length ? (
              <p className="lens-consent__also">
                Its scripts also run:{" "}
                {consent.plan.alsoRuns.map((c, i) => (
                  <span key={c}>
                    {i ? ", " : null}
                    <code className="u-mono lens-cmd">{c}</code>
                  </span>
                ))}
                .
              </p>
            ) : null}
            {"path" in consent.plan.source ? (
              <p className="lens-consent__where">
                In <code className="u-mono lens-cmd">{consent.plan.source.path}</code>. vanGogh asks again only if these commands or scripts change.
              </p>
            ) : null}
          </div>
        ) : (
          <>
            <Tabs
              value={mode}
              onValueChange={(m) => {
                setMode(m as Mode);
                setError(null);
              }}
            >
              <TabsList aria-label="Open from" variant="page" className="lens-source">
                <TabsTrigger value="folder"><IconFolder aria-hidden="true" />Folder</TabsTrigger>
                <TabsTrigger value="url"><IconWeb aria-hidden="true" />URL</TabsTrigger>
              </TabsList>
            </Tabs>
            {mode === "folder" ? (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  // Enter in the path field goes to that folder and reads it; once there, it opens it.
                  const p = path.trim();
                  if (p && isAbsolute(p) && p !== listing.data?.path) {
                    setError(null);
                    typed.current = false;
                    setBrowse(p);
                    setProbePath(p);
                  } else submit();
                }}
                style={{ display: "contents" }}
              >
                <Field label="Project path" htmlFor="oc-path" error={error ?? probeError ?? (listing.isError ? errorMessage(listing.error) : null)}>
                  <Input
                    id="oc-path"
                    autoFocus
                    placeholder="/home/you/Code/my-site"
                    value={path}
                    spellCheck={false}
                    invalid={!!error || !!probeError}
                    onChange={(e) => {
                      typed.current = true;
                      setPath(e.target.value);
                      setError(null);
                    }}
                  />
                </Field>
                <FolderBrowser
                  listing={listing.data}
                  pending={listing.isPending}
                  fetching={listing.isFetching}
                  onGo={(to) => {
                    setError(null);
                    typed.current = false;
                    setBrowse(to);
                  }}
                />
                <div className="lens-plan" aria-live="polite" data-state={plan ? "ready" : probe.isFetching ? "reading" : "idle"}>
                  {plan ? (
                    <>
                      <p className="lens-plan__summary">{plan.summary}</p>
                      <p className="lens-plan__effect">{planEffect(plan)}</p>
                    </>
                  ) : probe.isFetching && probePath === path.trim() ? (
                    <p className="lens-plan__effect">Reading the folder…</p>
                  ) : null}
                </div>
                <button type="submit" hidden />
              </form>
            ) : (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  submit();
                }}
                style={{ display: "contents" }}
              >
                <Field label="Address" htmlFor="oc-url" error={error}>
                  <Input
                    id="oc-url"
                    ref={urlRef}
                    autoFocus
                    placeholder="http://localhost:3000"
                    inputMode="url"
                    value={url}
                    spellCheck={false}
                    invalid={!!error}
                    onChange={(e) => {
                      setUrl(e.target.value);
                      setError(null);
                    }}
                  />
                </Field>
                <p className="lens-plan__effect">A site running on this computer or online. vanGogh captures every screen it can reach, at desktop, tablet and phone widths. Nothing runs.</p>
                <button type="submit" hidden />
              </form>
            )}
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
