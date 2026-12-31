import type { LibrarySwapItem, LibrarySummary } from "@vangogh/engine";
import { Button, ScrollArea, Skeleton } from "@vangogh/ui";
import { useQuery } from "@tanstack/react-query";
import { IconLibraryBook } from "@vangogh/ui/icons";
import { useState } from "react";
import { api } from "../../api";
import { errorMessage, useLibraries } from "../../api/queries";
import { titleIfTruncated } from "../../lib/text";
import { say } from "../messages";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { swapLibrary } from "./actions";
import { itemCounts, kindIcon } from "./itemDisplay";
import { enabledLibraries } from "./model";
import { useLibrariesModal } from "./state";

/*
 * Libraries ▸ This file ▸ a library ▸ Swap library (Figma § 11): choose the library to use
 * instead, see what matches by name (variants included) and what has no match ("None found":
 * it stays linked to the old library), optionally swap the default styles inside instances too,
 * then Swap — one undo step. The outcome is one calm line in the status bar.
 */

/** "8 matched · 2 none found" */
export function swapSummary(items: readonly LibrarySwapItem[]): string {
  const matched = items.filter((i) => i.to != null).length;
  const none = items.length - matched;
  return [`${matched} matched`, none ? `${none} none found` : ""].filter(Boolean).join(" · ");
}

export function SwapLibraryView({ from, to }: { from: string; to?: string }) {
  const libs = useLibraries(true, true);
  // A library that is gone (deleted, unpublished) can be swapped away from: its name as enabled.
  const enabledName = useDoc((s) => (s.doc ? enabledLibraries(s.doc).find((e) => e.fileKey === from)?.name : undefined));
  const fromName = libs.data?.find((l) => l.fileId === from)?.fileName ?? enabledName ?? "this library";
  return (
    <div className="lib-publish">
      {to ? <SwapPreview from={from} fromName={fromName} to={to} libs={libs.data ?? []} /> : <ChooseLibrary from={from} fromName={fromName} libs={libs} />}
    </div>
  );
}

function ChooseLibrary({ from, fromName, libs }: { from: string; fromName: string; libs: ReturnType<typeof useLibraries> }) {
  const fileId = useEditor((s) => s.fileId);
  const setView = useLibrariesModal((s) => s.setView);
  const choices = (libs.data ?? []).filter((l) => l.fileId !== from && l.fileId !== fileId);
  return (
    <>
      <ScrollArea className="libs__scroll">
        <div className="lib-publish__body">
          <div className="lib-publish__head">
            <span className="lib-detail__name">Swap library</span>
            <span className="u-muted">Choose the library to use instead of {fromName}. Its items replace this one's by name.</span>
          </div>
        </div>
        <section className="libs__section" aria-label="Choose library">
          {libs.isLoading ? (
            <Skeleton width="100%" height="var(--ui-size-44)" />
          ) : libs.isError ? (
            <p className="libs__error" role="alert">
              Couldn't load the libraries. {errorMessage(libs.error)}
            </p>
          ) : choices.length ? (
            choices.map((l) => <ChoiceRow key={l.fileId} lib={l} onChoose={() => setView({ kind: "swap", file: from, to: l.fileId })} />)
          ) : (
            <p className="libs__note">No other library is published in this workspace yet.</p>
          )}
        </section>
      </ScrollArea>
      <footer className="lib-publish__foot">
        <span />
        <Button onClick={() => setView({ kind: "list" })}>
          Cancel
        </Button>
      </footer>
    </>
  );
}

function ChoiceRow({ lib, onChoose }: { lib: LibrarySummary; onChoose: () => void }) {
  return (
    <div className="lib-row">
      <button type="button" className="lib-row__main" onClick={onChoose}>
        <span className="lib-row__icon">
          <IconLibraryBook />
        </span>
        <span className="lib-row__text">
          <span className="lib-row__name u-truncate" onPointerEnter={titleIfTruncated}>{lib.fileName}</span>
          <span className="lib-row__meta u-truncate" onPointerEnter={titleIfTruncated}>
            {lib.projectName} · {itemCounts(lib.items)}
          </span>
        </span>
      </button>
    </div>
  );
}

function SwapPreview({ from, fromName, to, libs }: { from: string; fromName: string; to: string; libs: readonly LibrarySummary[] }) {
  const fileId = useEditor((s) => s.fileId);
  const setView = useLibrariesModal((s) => s.setView);
  const toName = libs.find((l) => l.fileId === to)?.fileName ?? "the new library";
  const preview = useQuery({
    queryKey: ["libraries", "swap", fileId ?? "", from, to],
    queryFn: () => api.librarySwapPreview(fileId!, from, to),
    enabled: !!fileId,
    staleTime: 0,
  });
  const [styles, setStyles] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const items = preview.data?.items ?? [];
  const matched = items.filter((i) => i.to != null);
  const none = items.filter((i) => i.to == null);
  const swap = async () => {
    setBusy(true);
    setError(null);
    const out = await swapLibrary(from, to, styles);
    setBusy(false);
    if ("error" in out) return setError(out.error);
    const left = out.warnings.filter((w) => w.startsWith("None found")).length;
    say({ tone: "done", text: `Swapped ${fromName} for ${toName}.${left ? ` ${left} without a match still use ${fromName}.` : ""}` });
    setView({ kind: "list" });
  };
  return (
    <>
      <ScrollArea className="libs__scroll">
        <div className="lib-publish__body">
          <div className="lib-publish__head">
            <span className="lib-detail__name">
              Swap {fromName} for {toName}
            </span>
            <span className="u-muted">Matched by name, variants included. Instances keep their overrides; what has no match stays linked to {fromName}.</span>
          </div>
          {preview.isLoading ? (
            <Skeleton width="100%" height="var(--ui-size-80)" />
          ) : preview.isError ? (
            <p className="libs__error" role="alert">
              Couldn't compare the libraries. {errorMessage(preview.error)}
            </p>
          ) : !items.length ? (
            <p className="libs__note">This file uses nothing from {fromName}.</p>
          ) : (
            <div className="lib-changes" role="group" aria-label="What swaps">
              <div className="lib-change lib-change--all">
                <span>Items</span>
                <span className="u-muted">{swapSummary(items)}</span>
              </div>
              {[...matched, ...none].map((i) => (
                <div key={i.key} className="lib-change lib-swap__row" data-none={i.to == null || undefined}>
                  {kindIcon(i.kind)}
                  <span className="u-truncate" onPointerEnter={titleIfTruncated}>{i.name}</span>
                  <span className="lib-swap__to">{i.to == null ? "None found" : `→ ${toName}`}</span>
                </div>
              ))}
            </div>
          )}
          {items.length ? (
            <label className="lib-updates__all">
              <input type="checkbox" checked={styles} onChange={(e) => setStyles(e.currentTarget.checked)} />
              Swap default styles in instances
            </label>
          ) : null}
        </div>
      </ScrollArea>
      <footer className="lib-publish__foot">
        {error ? (
          <p className="libs__error" role="alert">
            {error}
          </p>
        ) : (
          <span />
        )}
        <Button onClick={() => setView({ kind: "swap", file: from })}>
          Choose another
        </Button>
        <Button variant="primary" disabled={!matched.length || busy} loading={busy} onClick={() => void swap()}>
          Swap library
        </Button>
      </footer>
    </>
  );
}
