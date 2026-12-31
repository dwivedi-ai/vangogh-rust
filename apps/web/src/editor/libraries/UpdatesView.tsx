import { libraryThumbnailUrl } from "../../api/assets";
import type { ItemUpdate, LibraryUpdates, Node, NodeId, VariableValue } from "@vangogh/engine";
import { Button, EmptyState, IconButton, ScrollArea, Skeleton } from "@vangogh/ui";
import { useQuery } from "@tanstack/react-query";
import { IconChevronLeft, IconChevronRight, IconRefresh } from "@vangogh/ui/icons";
import { useMemo, useState } from "react";
import { errorMessage, useFontRevision, useLibraryUpdates } from "../../api/queries";
import { fitSelection } from "../canvas/viewport";
import { colorToHex } from "../paint/color";
import { NodeThumb } from "../designSystem/NodeThumb";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { definitionsQuery, takeUpdates } from "./actions";
import { kindIcon } from "./itemDisplay";
import { copyOf, reviewVariant, updatesOnPage, usesOf } from "./model";
import { useLibrariesModal } from "./state";
import { titleIfTruncated } from "../../lib/text";

/*
 * Libraries ▸ Updates (Figma § 11): per library this file uses, the items its newer version
 * changed, each with Review and Update, and Update all — every library, every page, one undo
 * step. The list shows the current page's by default; "Show updates for all pages" widens it.
 * Items the library removed are listed apart: the file keeps its copies, nothing to take.
 */

export function UpdatesView() {
  const fileId = useEditor((s) => s.fileId);
  const pageId = useEditor((s) => s.pageId);
  const q = useLibraryUpdates(fileId);
  const [allPages, setAllPages] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const version = useDoc((s) => s.version);
  const all = useMemo(() => q.data ?? [], [q.data]);
  const onPage = useMemo(() => {
    const doc = docSnapshot().doc;
    return doc && pageId ? updatesOnPage(doc, pageId, all) : all;
  }, [all, pageId, version]); // eslint-disable-line react-hooks/exhaustive-deps
  const shown = allPages ? all : onPage;
  const changedAll = all.filter((l) => l.items.some((i) => i.change === "changed"));
  const take = async (what: string, updates: { file: string; items?: string[] }[]) => {
    setBusy(what);
    setError(null);
    setError(await takeUpdates(updates));
    setBusy(null);
  };
  if (q.isLoading) return <Skeleton width="100%" height="var(--ui-size-80)" />;
  if (q.isError)
    return <EmptyState title="Couldn't check for updates" description={errorMessage(q.error)} action={<Button onClick={() => void q.refetch()}>Try again</Button>} />;
  const elsewhere = all.reduce((n, l) => n + l.items.length, 0) - onPage.reduce((n, l) => n + l.items.length, 0);
  return (
    <div className="lib-updates">
      {/* Nothing to update: the empty state alone, no filter and no disabled Update all. */}
      {all.length ? (
        <div className="lib-updates__bar">
          <label className="lib-updates__all">
            <input type="checkbox" checked={allPages} onChange={(e) => setAllPages(e.currentTarget.checked)} />
            Show updates for all pages
          </label>
        </div>
      ) : null}
      <ScrollArea className="libs__scroll">
        {!all.length ? (
          <EmptyState icon={<IconRefresh />} title="Everything is up to date" description="When a library this file uses publishes changes, they wait here for you to review and take." />
        ) : !shown.length ? (
          <p className="libs__note">
            No updates on this page. {elsewhere} on other pages —{" "}
            <button type="button" className="libs__link" onClick={() => setAllPages(true)}>
              show updates for all pages
            </button>
            .
          </p>
        ) : (
          shown.map((l) => (
            <section key={l.file} className="libs__section" aria-label={l.fileName}>
              {/* 745:135: the library's name alone; each row says its own version step. */}
              <h3 className="libs__section-title">{l.fileName}</h3>
              {l.items
                .filter((i) => i.change === "changed")
                .map((i) => (
                  <UpdateRow key={i.key} library={l} item={i} busy={busy === `${l.file}:${i.key}`} disabled={!!busy} onUpdate={() => void take(`${l.file}:${i.key}`, [{ file: l.file, items: [i.key] }])} />
                ))}
              {l.items.some((i) => i.change === "removed") ? (
                <p className="libs__note">
                  Removed from the library (this file keeps its copies): {l.items.filter((i) => i.change === "removed").map((i) => i.name).join(", ")}
                </p>
              ) : null}
            </section>
          ))
        )}
      </ScrollArea>
      {all.length ? (
        <footer className="lib-publish__foot">
          {error ? (
            <p className="libs__error" role="alert">
              {error}
            </p>
          ) : (
            <span />
          )}
          {/* The list may show one page; this takes every changed library on every page (745:135). */}
          <Button variant="primary" disabled={!changedAll.length || !!busy} loading={busy === "all"} onClick={() => void take("all", changedAll.map((l) => ({ file: l.file })))}>
            Update all libraries on all pages
          </Button>
        </footer>
      ) : null}
    </div>
  );
}

function UpdateRow({ library, item, busy, disabled, onUpdate }: { library: LibraryUpdates; item: ItemUpdate; busy: boolean; disabled: boolean; onUpdate: () => void }) {
  const setView = useLibrariesModal((s) => s.setView);
  return (
    <div className="lib-row lib-row--update">
      <span className="lib-row__icon" data-kind={item.kind}>{kindIcon(item.kind)}</span>
      <span className="lib-row__text">
        <span className="lib-row__name u-truncate" onPointerEnter={titleIfTruncated}>{item.name}</span>
        <span className="lib-row__meta">
          Version {item.from} → {library.version}
        </span>
      </span>
      <Button onClick={() => setView({ kind: "review", file: library.file, key: item.key })}>
        Review
      </Button>
      <Button disabled={disabled} loading={busy} onClick={onUpdate}>
        Update
      </Button>
    </div>
  );
}

/* ---------- Review update: before / after, and where it is used ---------- */

const COMPARE = [
  { value: "side", label: "Side by side" },
  { value: "overlay", label: "Overlay" },
] as const;

export function ReviewUpdate({ file, itemKey }: { file: string; itemKey: string }) {
  const fileId = useEditor((s) => s.fileId);
  const pageId = useEditor((s) => s.pageId);
  const updates = useLibraryUpdates(fileId);
  const library = updates.data?.find((l) => l.file === file);
  const item = library?.items.find((i) => i.key === itemKey);
  const copy = useDoc((s) => (s.doc ? copyOf(s.doc, file, itemKey) : undefined));
  const after = useQuery(definitionsQuery(file, [itemKey]));
  const next = after.data?.definitions.find((n) => n.id === itemKey);
  const [mode, setMode] = useState<"side" | "overlay">("side");
  const [opacity, setOpacity] = useState(50);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const setView = useLibrariesModal((s) => s.setView);
  const uses = useDoc((s) => (s.doc && copy && pageId ? usesOf(s.doc, pageId, copy.id) : []), (a, b) => a.join() === b.join());
  const [at, setAt] = useState(-1);
  // A set is pictured by one variant (the selected instance's, the page's, else the default).
  const selection = useEditor((s) => s.selection);
  const variant = useDoc((s) => (s.doc && copy?.kind === "componentSet" ? reviewVariant(s.doc, copy.id, pageId, selection) : undefined));
  if (updates.isLoading) return <Skeleton width="100%" height="var(--ui-size-160)" />;
  if (!library || !item || !copy)
    return (
      <EmptyState
        title="This update was taken"
        description="The file has this item's latest version now."
        action={<Button onClick={() => setView({ kind: "list" })}>Back to updates</Button>}
      />
    );
  const take = async (what: string, updates: { file: string; items?: string[] }[]) => {
    setBusy(what);
    setError(null);
    const err = await takeUpdates(updates);
    setBusy(null);
    if (err) setError(err);
    else setView({ kind: "list" });
  };
  const step = (d: 1 | -1) => {
    if (!uses.length) return;
    const i = (at + d + uses.length) % uses.length;
    setAt(i);
    useEditor.getState().select([uses[i]!]);
    fitSelection();
  };
  const component = item.kind === "component" || item.kind === "componentSet";
  // The pictured node, here and in the library's latest version (a variant keeps its key there).
  const here = variant ?? copy;
  const there = variant?.library?.key ?? itemKey;
  const label = variant ? `${item.name}, ${variant.name}` : item.name;
  return (
    <div className="lib-review">
      <ScrollArea className="libs__scroll">
        <div className="lib-review__body">
          <div className="lib-review__head">
            {kindIcon(item.kind)}
            <span className="lib-detail__name u-truncate" onPointerEnter={titleIfTruncated}>{item.name}</span>
            <span className="u-muted">
              {library.fileName} · version {item.from} → {library.version}
            </span>
          </div>
          {component ? (
            <>
              {variant ? (
                <p className="lib-review__variant u-truncate" title={variant.name}>
                  Showing {variant.name}
                </p>
              ) : null}
              <div className="lib-review__modes">
                <div className="seg" role="radiogroup" aria-label="Compare">
                  {COMPARE.map((m) => (
                    <button
                      key={m.value}
                      type="button"
                      role="radio"
                      aria-checked={mode === m.value}
                      className="seg__btn"
                      tabIndex={mode === m.value ? 0 : -1}
                      onClick={() => setMode(m.value)}
                      onKeyDown={(e) => {
                        if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
                          e.preventDefault();
                          setMode(mode === "side" ? "overlay" : "side");
                          (e.currentTarget.parentElement?.querySelector(`[aria-checked="false"]`) as HTMLElement | null)?.focus();
                        }
                      }}
                    >
                      {m.label}
                    </button>
                  ))}
                </div>
                {mode === "overlay" ? (
                  <label className="lib-review__opacity">
                    <span className="u-muted">New</span>
                    <input type="range" min={0} max={100} value={opacity} onChange={(e) => setOpacity(Number(e.currentTarget.value))} aria-label="Opacity of the new version" />
                    <span className="u-mono">{opacity}%</span>
                  </label>
                ) : null}
              </div>
              {mode === "side" ? (
                <div className="lib-review__pair">
                  <figure>
                    <NodeThumb id={here.id} alt={`${label}, this file's version`} className="lib-review__pic" />
                    <figcaption>This file · version {item.from}</figcaption>
                  </figure>
                  <figure>
                    <LibraryThumb file={file} node={there} version={library.version} alt={`${label}, version ${library.version}`} className="lib-review__pic" />
                    <figcaption>Library · version {library.version}</figcaption>
                  </figure>
                </div>
              ) : (
                <figure className="lib-review__overlay">
                  <div className="lib-review__stack">
                    <NodeThumb id={here.id} alt={`${label}, this file's version`} className="lib-review__pic" />
                    <span className="lib-review__over" style={{ opacity: opacity / 100 }}>
                      <LibraryThumb file={file} node={there} version={library.version} alt={`${label}, version ${library.version}`} className="lib-review__pic" />
                    </span>
                  </div>
                  <figcaption>
                    This file (version {item.from}) under the library's version {library.version}
                  </figcaption>
                </figure>
              )}
            </>
          ) : (
            <ValueDiff before={copy} after={next} loading={after.isLoading} />
          )}
          <div className="lib-review__uses">
            <span className="u-muted">{uses.length ? `${at >= 0 ? `${at + 1} of ` : ""}${uses.length} use${uses.length === 1 ? "" : "s"} on this page` : "Not used on this page"}</span>
            <IconButton label="Previous use" icon={<IconChevronLeft />} size="sm" disabled={!uses.length} onClick={() => step(-1)} />
            <IconButton label="Next use" icon={<IconChevronRight />} size="sm" disabled={!uses.length} onClick={() => step(1)} />
          </div>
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
        <Button disabled={!!busy} loading={busy === "all"} onClick={() => void take("all", [{ file }])}>
          Update all from {library.fileName}
        </Button>
        <Button variant="primary" disabled={!!busy} loading={busy === "one"} onClick={() => void take("one", [{ file, items: [itemKey] }])}>
          Update
        </Button>
      </footer>
    </div>
  );
}

/** A layer of a library's latest version, drawn by the server; `fallback` shows until it loads (or when it can't). */
export function LibraryThumb({ file, node, version, alt, className, fallback }: { file: string; node: NodeId; version: number; alt: string; className?: string; fallback?: React.ReactNode }) {
  const src = libraryThumbnailUrl(file, node, version, useFontRevision());
  const [loaded, setLoaded] = useState<{ src: string; ok: boolean } | null>(null);
  const state = loaded?.src === src ? (loaded.ok ? "ready" : "failed") : "loading";
  return (
    <span className={["node-thumb", className].filter(Boolean).join(" ")} data-state={state}>
      {state !== "ready" ? <span className="node-thumb__fallback">{fallback ?? null}</span> : null}
      {state === "failed" ? null : <img key={src} src={src} alt={alt} draggable={false} onLoad={() => setLoaded({ src, ok: true })} onError={() => setLoaded({ src, ok: false })} />}
    </span>
  );
}

/** A variable's values per mode (or a style's), this file's against the library's. */
function ValueDiff({ before, after, loading }: { before: Node; after: Node | undefined; loading: boolean }) {
  if (loading) return <Skeleton width="100%" height="var(--ui-size-60)" />;
  const rows: [string, string, string][] = [];
  if (before.variable || after?.variable) {
    const modes = new Set([...Object.keys(before.variable?.valuesByMode ?? {}), ...Object.keys(after?.variable?.valuesByMode ?? {})]);
    const collection = before.parent ? docSnapshot().doc?.get(before.parent)?.variableCollection : undefined;
    for (const m of modes) {
      const name = collection?.modes.find((x) => x.modeId === m)?.name ?? m;
      rows.push([name, show(before.variable?.valuesByMode[m]), show(after?.variable?.valuesByMode[m])]);
    }
  } else {
    rows.push(["Style", "This file's", "Changed in the library"]);
  }
  if (before.name !== after?.name && after) rows.unshift(["Name", before.name, after.name]);
  return (
    <table className="lib-diff">
      <thead>
        <tr>
          <th />
          <th>This file</th>
          <th>Library</th>
        </tr>
      </thead>
      <tbody>
        {rows.map(([k, a, b]) => (
          <tr key={k} data-changed={a !== b || undefined}>
            <th>{k}</th>
            <td>{a}</td>
            <td>{b}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function show(v: VariableValue | undefined): string {
  if (v === undefined) return "—";
  if (typeof v === "object" && v && "type" in v && v.type === "variableAlias") return `→ ${docSnapshot().doc?.get(v.id)?.name ?? v.id}`;
  if (typeof v === "object" && v && "r" in v) return colorToHex(v);
  return String(v);
}
