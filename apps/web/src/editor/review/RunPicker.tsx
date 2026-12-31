import type { Op, RunState } from "@vangogh/engine";
import { Menu, MenuContent, MenuLabel, MenuRadioGroup, MenuRadioItem, MenuSearch, MenuTrigger, OverflowText, menuMetrics, overlayMetrics } from "@vangogh/ui";
import { IconChevronDown } from "@vangogh/ui/icons";
import { useState } from "react";
import { plural } from "../../lib/text";
import { useEditor } from "../store";
import { ProposalThumbnail } from "./ProposalThumbnail";

const directionOf = (run: RunState) => /^Direction ([AB])\n/.exec(run.info.prompt)?.[1];

/** The request as the person wrote it: its first line, or after a direction's "Direction A" line. */
function requestText(run: RunState): string {
  const lines = run.info.prompt.split("\n").map((l) => l.trim()).filter(Boolean);
  return (directionOf(run) ? lines[1] : lines[0]) ?? run.info.prompt.trim();
}

/** "Direction A" for a two-direction run, else its summary. */
export function proposalName(run: RunState): string {
  const direction = directionOf(run);
  return direction ? `Direction ${direction}` : (run.info.summary ?? requestText(run));
}

/**
 * Distinct changes in staged ops, the way the review counts them (new layer trees, changed layers,
 * removed layers), without building the preview. Null for a saved draft whose ops aren't loaded yet.
 */
export function stagedChanges(run: RunState): number | null {
  const ops: readonly Op[] = run.ops;
  if (!ops.length) return null;
  const created = new Set<string>();
  const deleted = new Set<string>();
  for (const op of ops) {
    if (op.op === "create") created.add(op.node.id);
    else if (op.op === "delete") deleted.add(op.id);
  }
  const roots = ops.filter((op) => op.op === "create" && !deleted.has(op.node.id) && !(op.node.parent && created.has(op.node.parent))).length;
  const changed = new Set(ops.flatMap((op) => (op.op === "set" || op.op === "move") && !created.has(op.id) && !deleted.has(op.id) ? [op.id] : []));
  const removed = [...deleted].filter((id) => !created.has(id)).length;
  return roots + changed.size + removed;
}

const clock = (iso: string) => {
  const t = new Date(iso);
  return Number.isNaN(t.getTime()) ? "" : t.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
};

interface PickerRow {
  run: RunState;
  /** The distinguishing words: a direction, a summary, or the request when summaries repeat. */
  name: string;
  /** "Suggestion 2 · 1 change · 14:07": the number only when names still collide. */
  meta: string;
}

/**
 * M-01 §8: what tells suggestions apart. Directions first, then the summary; summaries that repeat
 * give way to the request that asked for them; requests that repeat too keep their suggestion number.
 * Then the change count (omitted until known) and the local time. Oldest first, numbered from 1.
 */
export function pickerRows(oldest: readonly RunState[]): PickerRow[] {
  const count = (names: string[]) => names.reduce((m, n) => m.set(n, (m.get(n) ?? 0) + 1), new Map<string, number>());
  const first = oldest.map(proposalName);
  const seen = count(first);
  const names = oldest.map((r, i) => (seen.get(first[i]!)! > 1 && !directionOf(r) ? requestText(r) : first[i]!));
  const again = count(names);
  return oldest.map((run, i) => {
    const direction = directionOf(run);
    const name = direction && run.info.summary ? `${names[i]} · ${run.info.summary}` : names[i]!;
    const changes = stagedChanges(run);
    const meta = [again.get(names[i]!)! > 1 ? `Suggestion ${i + 1}` : null, changes === null ? null : plural(changes, "change"), clock(run.info.finishedAt ?? run.info.createdAt) || null]
      .filter(Boolean).join(" · ");
    return { run, name, meta };
  });
}

/** How far below the trigger the menu opens: 4 px clear of the floating bar or panel header it sits in. */
function clearance(trigger: HTMLElement | null): number {
  const host = trigger?.closest<HTMLElement>(".review-bar, .rv-head");
  if (!trigger || !host) return overlayMetrics.menu;
  return Math.max(0, host.getBoundingClientRect().bottom - trigger.getBoundingClientRect().bottom) + overlayMetrics.menu;
}

/** "2 of 3" (R-01, R-02, M-01): which waiting suggestion the canvas and the panel show. Its accessible
 * name is the whole "Suggestion 2 of 3". `runs` is newest first; suggestions are numbered oldest first.
 * Choosing one shows its After and never accepts or rejects anything. Twelve or more gain a search. */
export function RunPicker({ runs: newest, selected }: { runs: readonly RunState[]; selected: string }) {
  const rows = pickerRows([...newest].reverse());
  const at = rows.findIndex((r) => r.run.info.runId === selected);
  const [offset, setOffset] = useState<number>(overlayMetrics.menu);
  const [query, setQuery] = useState("");
  const searchable = rows.length >= menuMetrics.searchAt;
  const q = searchable ? query.trim().toLowerCase() : "";
  const shown = q ? rows.filter((r) => `${r.name} ${requestText(r.run)} ${r.run.info.summary ?? ""} ${r.meta}`.toLowerCase().includes(q)) : rows;
  const label = `Suggestion ${at + 1} of ${rows.length}`;
  return (
    <Menu onOpenChange={(open) => { if (!open) setQuery(""); }}>
      <MenuTrigger asChild>
        <button type="button" className="rv-picker" aria-label={label} onPointerDown={(e) => setOffset(clearance(e.currentTarget))} onKeyDown={(e) => setOffset(clearance(e.currentTarget))}>
          <span className="rv-picker__count">{`${at + 1} of ${rows.length}`}</span>
          <IconChevronDown aria-hidden />
        </button>
      </MenuTrigger>
      <MenuContent
        align="end"
        sideOffset={offset}
        className="rv-picker__menu"
        rows={menuMetrics.richRows}
        header={searchable ? <MenuSearch value={query} onChange={setQuery} placeholder="Find a suggestion" label="Find a suggestion" /> : undefined}
      >
        <MenuRadioGroup value={selected} onValueChange={(id) => useEditor.getState().setReviewRun(id)}>
          {shown.map(({ run, name, meta }) => (
            <MenuRadioItem key={run.info.runId} value={run.info.runId} className="rv-picker__row" textValue={name} aria-label={[name, ...meta.split(" · ")].join(", ")}>
              <span className="rv-picker__item">
                <ProposalThumbnail label={proposalName(run)} run={run} />
                <span className="rv-picker__text">
                  <OverflowText className="rv-picker__name" text={name} middle />
                  <span className="rv-picker__meta">{meta}</span>
                </span>
              </span>
            </MenuRadioItem>
          ))}
        </MenuRadioGroup>
        {q && !shown.length ? <MenuLabel>No suggestions match “{query.trim()}”</MenuLabel> : null}
      </MenuContent>
    </Menu>
  );
}
