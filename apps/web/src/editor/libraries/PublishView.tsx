import type { ItemChange, PublishChange } from "@vangogh/engine";
import { Button, ScrollArea, Skeleton } from "@vangogh/ui";
import { useEffect, useMemo, useRef, useState } from "react";
import { errorMessage, useFile, useLibraryPreview } from "../../api/queries";
import { useEditor } from "../store";
import { publishLibrary } from "./actions";
import { kindIcon } from "./itemDisplay";
import { useLibrariesModal } from "./state";
import { titleIfTruncated } from "../../lib/text";

/*
 * Libraries ▸ This file ▸ Publish (Figma § 11): a description, then the changes since the last
 * version — added / changed / removed components, styles and variables — each with a checkbox and
 * a master checkbox over all. A change not chosen stays unpublished (it shows again next time); a
 * change brings the changes it must publish with — what it uses, the other variables of a collection
 * whose modes changed — and says why under its name (checking one checks those; unchecking one
 * unchecks what needs it). Hidden items never publish; they are listed, with why. The changes are the person's own
 * edits, so they start chosen, as in Figma. Publish sends the changes as listed (their hashes):
 * one that changed since the list was read refuses the publish, and the list is read again —
 * a person publishes only what they reviewed.
 */

const CHANGE_LABEL: Record<ItemChange, string> = { added: "Added", changed: "Changed", removed: "Removed" };

/** `chosen` with `key` checked (and what it requires) or unchecked (and what requires it). */
export function toggleChange(changes: readonly PublishChange[], chosen: ReadonlySet<string>, key: string, on: boolean): Set<string> {
  const out = new Set(chosen);
  const queue = [key];
  while (queue.length) {
    const k = queue.pop()!;
    if (on ? out.has(k) : !out.has(k)) continue;
    if (on) out.add(k);
    else out.delete(k);
    if (on) queue.push(...(changes.find((c) => c.key === k)?.requires ?? []));
    else queue.push(...changes.filter((c) => c.requires.includes(k)).map((c) => c.key));
  }
  return out;
}

/** The chosen changes as the person saw them (key and hash) — always the explicit list, all chosen or not. */
export function reviewedChoice(changes: readonly PublishChange[], chosen: ReadonlySet<string>): { key: string; hash: string }[] {
  return changes.filter((c) => chosen.has(c.key)).map((c) => ({ key: c.key, hash: c.hash }));
}

export function PublishView() {
  const fileId = useEditor((s) => s.fileId);
  const preview = useLibraryPreview(fileId, true);
  const fileName = useFile(fileId ?? "").data?.name ?? "this file";
  const { setView, setPublished } = useLibrariesModal();
  const changes = useMemo(() => preview.data?.changes ?? [], [preview.data]);
  const [description, setDescription] = useState("");
  const [chosen, setChosen] = useState<Set<string> | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const textRef = useRef<HTMLTextAreaElement>(null);
  useEffect(() => textRef.current?.focus(), []);
  // Start with every change chosen; keep the person's choice as the list refreshes (new changes come in chosen).
  const seen = useRef<Set<string>>(new Set());
  useEffect(() => {
    if (!preview.data) return;
    setChosen((c) => {
      const next = new Set([...(c ?? [])].filter((k) => changes.some((x) => x.key === k)));
      for (const x of changes) if (!seen.current.has(x.key)) next.add(x.key);
      seen.current = new Set(changes.map((x) => x.key));
      return next;
    });
  }, [preview.data, changes]);
  const picked = chosen ?? new Set<string>();
  const all = changes.length > 0 && picked.size === changes.length;
  const some = picked.size > 0 && !all;
  const hidden = preview.data?.hidden ?? [];
  const reason = preview.data?.reason;
  const publish = async () => {
    if (!fileId || !picked.size) return;
    setBusy(true);
    setError(null);
    // Exactly what the person saw and chose: the server refuses if any of it changed since.
    const out = await publishLibrary(fileId, description, reviewedChoice(changes, picked));
    setBusy(false);
    if ("error" in out) {
      setError(out.error);
      void preview.refetch();
    } else setPublished(out.version);
  };
  const groups = (["added", "changed", "removed"] as const).map((k) => [k, changes.filter((c) => c.change === k)] as const).filter(([, list]) => list.length);
  return (
    <div className="lib-publish">
      <ScrollArea className="libs__scroll">
        <div className="lib-publish__body">
          <div className="lib-publish__head">
            <span className="lib-detail__name">Publish {fileName}</span>
            <span className="u-muted">{preview.data?.published != null ? `Version ${preview.data.published} → ${preview.data.published + 1}` : "First version"} · files that use it get these as updates</span>
          </div>
          <label className="bui-field">
            <span className="bui-field__label">Description</span>
            <textarea
              ref={textRef}
              className="lib-publish__desc"
              placeholder="What changed (shown to files that use this library)"
              value={description}
              rows={3}
              onChange={(e) => setDescription(e.target.value)}
            />
          </label>
          {preview.isLoading ? (
            <Skeleton width="100%" height="var(--ui-size-80)" />
          ) : preview.isError ? (
            <p className="libs__error" role="alert">
              Couldn't list the changes. {errorMessage(preview.error)}
            </p>
          ) : !changes.length ? (
            <p className="libs__note">{reason ?? "Nothing to publish."}</p>
          ) : (
            <div className="lib-changes" role="group" aria-label="Changes">
              <label className="lib-change lib-change--all">
                <input
                  type="checkbox"
                  checked={all}
                  ref={(el) => {
                    if (el) el.indeterminate = some;
                  }}
                  onChange={(e) => setChosen(e.currentTarget.checked ? new Set(changes.map((c) => c.key)) : new Set())}
                />
                <span>Changes</span>
                <span className="u-muted">
                  {picked.size} of {changes.length}
                </span>
              </label>
              {groups.map(([kind, list]) => (
                <section key={kind} aria-label={CHANGE_LABEL[kind]}>
                  <h4 className="lib-changes__group">{CHANGE_LABEL[kind]}</h4>
                  {list.map((c) => (
                    <label key={c.key} className="lib-change">
                      <input type="checkbox" checked={picked.has(c.key)} onChange={(e) => setChosen(toggleChange(changes, picked, c.key, e.currentTarget.checked))} />
                      {kindIcon(c.kind)}
                      <span className="lib-change__text">
                        <span className="u-truncate" onPointerEnter={titleIfTruncated}>{c.name}</span>
                        {/* What must go with it, and why — checking or unchecking it takes those along. */}
                        {c.why.length ? <span className="lib-change__why">{c.why.join(" ")}</span> : null}
                      </span>
                    </label>
                  ))}
                </section>
              ))}
            </div>
          )}
          {hidden.length ? (
            <details className="lib-hidden">
              <summary>
                {hidden.length} hidden from publishing
              </summary>
              <ul>
                {hidden.map((h) => (
                  <li key={h.key}>
                    {kindIcon(h.kind)}
                    <span className="u-truncate" onPointerEnter={titleIfTruncated}>{h.name}</span>
                    <span className="u-muted">{h.reason}</span>
                  </li>
                ))}
              </ul>
            </details>
          ) : null}
        </div>
      </ScrollArea>
      <footer className="lib-publish__foot">
        {error ? (
          <p className="libs__error" role="alert">
            {error}
          </p>
        ) : !picked.size && changes.length ? (
          <p className="libs__note">Choose the changes to publish.</p>
        ) : (
          <span />
        )}
        <Button onClick={() => setView({ kind: "list" })}>
          Cancel
        </Button>
        <Button variant="primary" disabled={!picked.size || busy} loading={busy} onClick={() => void publish()}>
          Publish
        </Button>
      </footer>
    </div>
  );
}
