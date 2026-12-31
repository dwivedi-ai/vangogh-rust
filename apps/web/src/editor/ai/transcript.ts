import { isActiveRun, type AiEvent, type Commitment, type LayoutCheck, type MissingEvidence, type NodeId, type Op, type RunInfo, type RunState } from "@vangogh/engine";
import { plural } from "../../lib/text";
import type { SessionInfo, SessionRun, StepSummary } from "../../api/types";

/** The names a run's staged changes give layers: the layers it adds aren't in the document yet. */
export function stagedNames(ops: readonly Op[]): Map<NodeId, string> {
  const names = new Map<NodeId, string>();
  for (const op of ops) {
    if (op.op === "create" && op.node.name) names.set(op.node.id, op.node.name);
    else if (op.op === "set" && op.path === "name" && typeof op.value === "string") names.set(op.id, op.value);
  }
  return names;
}

const sameStep = (a: StepSummary, b: StepSummary) => a.tool === b.tool && a.ok === b.ok && a.summary === b.summary;
const savedStep = (s: StepSummary) => ({ tool: s.tool ?? "tool", native: s.native, ok: !!s.ok, summary: s.summary ?? "", changed: [] });

/** Live events have layer highlights but no sequence numbers. A reconnect can lose or
 * duplicate events. Keep the complete saved order unless the live list matches it, or both
 * together make up the `count`: an agent went on with its run after the saved steps. */
export function transcriptSteps(saved: readonly StepSummary[] = [], events: readonly AiEvent[] = [], count?: number, working = false) {
  const live = events.flatMap((e) => e.kind === "tool"
    ? [{ tool: e.name ?? "tool", native: e.native, ok: !!e.ok, summary: e.summary ?? "", changed: e.changed ?? [] }]
    : []);
  if (saved.length && live.length && saved.length + live.length === count) return [...saved.map(savedStep), ...live];
  if (!saved.length || (live.length > saved.length && (working || saved.length !== count))) return live;
  if (live.length === saved.length && live.every((s, i) => sameStep(s, saved[i]!))) return live;
  return saved.map(savedStep);
}

/** A live partial answer can be longer than the final response. The saved
 * answer is authoritative unless the tab has a longer copy of the same text. */
export function transcriptText(saved = "", events: readonly AiEvent[] = []) {
  const live = events.flatMap((e) => e.kind === "text" && e.text.trim() ? [e.text.trim()] : []).join("\n\n");
  const final = saved.trim();
  return !final || live.startsWith(final) ? live : final;
}

/** The socket normally has the latest decision. A session refetch during a disconnect
 * can already have the result of a run, review or undo that the socket missed. */
function transcriptInfo(saved: SessionRun | null, live?: RunInfo): RunInfo {
  if (!saved) return live!;
  if (!live || saved.status === "reverted") return saved;
  // Its agent went on with it since: the other one shows the stint before.
  if (live.createdAt !== saved.createdAt) return live.createdAt > saved.createdAt ? live : saved;
  if (live.status === "running" && saved.status !== "running") return saved;
  if (live.status === "awaitingReview" && !isActiveRun(saved.status)) return saved;
  // Restaging a partial decision invalidates the check while review can stay open.
  if (saved.status === live.status && live.work?.state === "checked" && saved.work && saved.work.state !== "checked") return saved;
  if (saved.status === live.status && saved.work?.commitments?.some(c => measured(c) && !c.targets.length
    && live.work?.commitments?.some(item => item.id === c.id && item.targets.length))) return saved;
  return live;
}

export function transcriptRun(saved: SessionRun | null, live: RunState | null) {
  const info = transcriptInfo(saved, live?.info);
  return {
    info,
    text: transcriptText(saved?.text, live?.events),
    steps: transcriptSteps(saved?.steps, live?.events, info.stepCount, info.status === "running"),
  };
}

const measures: Record<string, string> = {
  left: "left edge", right: "right edge", top: "top edge", bottom: "bottom edge",
  centerX: "horizontal center", centerY: "vertical center", firstBaseline: "first baseline",
  gapX: "horizontal gap", gapY: "vertical gap", count: "layer count",
};

/** A current check or an earlier unmet requirement. */
const measured = (c: Commitment) => !!c.check || !!c.standing?.length;

function checkParts(check?: LayoutCheck) {
  const parts = [];
  if (check?.align) parts.push(`shared ${measures[check.align]}`);
  if (check?.gapX != null) parts.push(`${check.gapX} px horizontal gaps`);
  if (check?.gapY != null) parts.push(`${check.gapY} px vertical gaps`);
  return parts;
}

const aligned: Record<string, string> = {
  left: "left-aligned", right: "right-aligned", top: "top-aligned", bottom: "bottom-aligned",
  centerX: "centered horizontally", centerY: "centered vertically", firstBaseline: "baselines aligned",
};

/** What only a person can confirm, because vanGogh could not draw it: one sentence saying what to look at. */
export function lookAt(layer: string, cause: MissingEvidence) {
  switch (cause) {
    case "image": return `Look at ${layer}: an image there did not load, so vanGogh could not check that it shows.`;
    case "unreadable": return `Look at ${layer}: this run could not read it, so vanGogh could not check that it shows.`;
    case "undrawable": return `Look at ${layer}: vanGogh could not draw it to check that it shows.`;
  }
}

/** The receipt for deliverables that passed, in one line. A pass means every measured layer clearly shows. */
export function checkedLine(items: readonly Commitment[]) {
  if (items.length !== 1) return `Checked: ${plural(items.length, "deliverable")} met, all visible`;
  const { check, result } = items[0]!;
  const parts = [plural(result?.state === "passed" ? result.subjects : 0, "layer")];
  const { gapX, gapY } = check ?? {};
  if (gapX != null && gapY != null && gapX !== gapY) parts.push(`${gapX} px horizontal gaps`, `${gapY} px vertical gaps`);
  else if ((gapX ?? gapY) != null) parts.push(`${gapX ?? gapY} px gaps`);
  if (check?.align) parts.push(aligned[check.align] ?? check.align);
  return `Checked: ${[...parts, "all visible"].join(", ")}`;
}

/** These describe the submitted draft. Generic lint cannot establish whether
 * the agent linked every part of the brief or chose the right measurements. */
function workEvidence({ check, result, standing }: Commitment, nameOf: (id: string) => string) {
  // A requirement replaced while failing still applies. Name it with its result.
  const kept = (standing ?? []).map(r =>
    [`Earlier requirement still applies`, ...checkParts(r.check),
      ...(r.check.count != null ? [plural(r.check.count, "layer")] : []), r.targets.map(nameOf).join(", ")].join(" · "));
  if (!result || result.state === "unverified") return [`Unverified · ${result?.reason ?? "No measurement recorded."}`, ...kept];
  if (result.state === "unseen") return [lookAt(nameOf(result.layer), result.cause), ...kept];
  if (result.state === "passed") {
    return [[`Submitted layout passed · ${plural(result.subjects, "layer")}`, ...checkParts(check)].join(" · ")];
  }
  return [`Submitted layout · ${plural(result.failures, "difference")}`, ...result.examples.map(ex => {
    const pair = ex.against ? `${nameOf(ex.against)} → ${nameOf(ex.target)}` : nameOf(ex.target);
    const unit = ex.property === "count" ? "" : " px";
    return `${pair} · ${measures[ex.property] ?? ex.property} ${Number(ex.actual.toFixed(6))}${unit}, expected ${ex.expected}${unit}`;
  }), ...(result.unverified ? [`Also unverified · ${result.unverified}`] : []), ...kept];
}

/** A repaired command or an accepted proposal can still leave work open. */
export function transcriptWork({ status, work, stoppedEarly }: RunInfo, nameOf: (id: string) => string = id => id) {
  if (!work || status === "rejected" || status === "reverted") return;
  const open = new Set(work.remaining);
  const notes = (work.kept ?? []).map(({ layers, why }) => {
    const names = layers.slice(0, 3).map(nameOf).join(", ") + (layers.length > 3 ? ` and ${layers.length - 3} more` : "");
    return { layers, names, text: `Left on purpose · ${why.trim().replace(/\.$/, "")}` };
  });
  const refused = work.refused?.filter((r) => !r.flagged).length ?? 0;
  if (refused) notes.push({ layers: [], names: "", text: `${plural(refused, "change")} refused and not made` });
  // What the agent says is still open names the problem already.
  if (!work.remaining.length && work.refused?.some((r) => r.flagged)) notes.push({ layers: [], names: "", text: "A problem vanGogh found was not shown to be fixed" });
  const linked = [];
  for (const item of work.commitments ?? []) {
    if (!item.targets.length) {
      open.add(item.expected);
      continue;
    }
    const result = item.result;
    // Only a person can confirm an unseen layer; the agent has nothing left to do there.
    const look = result?.state === "unseen" ? lookAt(nameOf(result.layer), result.cause) : undefined;
    const pending = measured(item) && result?.state !== "passed" && !look;
    linked.push({ item, pending, look, evidence: workEvidence(item, nameOf) });
  }
  for (const { item, pending } of linked) if (pending) open.delete(item.expected);
  linked.sort((a, b) => Number(b.pending) - Number(a.pending));
  let note;
  if (work.state === "partial" && !open.size && !linked[0]?.pending && !stoppedEarly) note = "An update still needs attention.";
  // An unseen layer's sentence already says what is unverified and what to look at.
  const explained = linked.some(l => l.look);
  if (work.state === "unverified" && !explained) note = "The final result has not been verified.";
  return { open, linked, notes, note };
}

/** The steps of refused changes that nothing made later. Receipts index the full sequence, so an
 * incomplete one (a lost or repeated event) names none; the receipt's own note still counts them. */
export function unmadeSteps({ work, status, stepCount }: RunInfo, steps: readonly StepSummary[]): ReadonlySet<number> {
  const refused = work?.refused?.map((r) => r.step) ?? [];
  return new Set(status !== "running" && steps.length === stepCount && refused.every((i) => steps[i]?.ok === false) ? refused : []);
}

/** One run as the transcript sees it (persisted, possibly overlaid with live state). */
interface TranscriptRun {
  info: RunInfo;
  text: string;
  steps: readonly StepSummary[];
}

const STATUS: Record<RunInfo["status"], string> = {
  running: "Running",
  awaitingReview: "Awaiting review",
  completed: "Answered",
  applied: "Applied",
  rejected: "Rejected",
  failed: "Failed",
  cancelled: "Stopped",
  reverted: "Undone",
};

// Keep provider and user text inert in Markdown readers, including remote images and raw HTML.
const plain = (s: string) => s.replace(/[&<>\x60\[\]\\]/g, (c) => `&#${c.charCodeAt(0)};`);

const quote = (s: string) =>
  s
    .trim()
    .split("\n")
    .map((l) => `> ${l}`)
    .join("\n");

/** A session as Markdown: every prompt, what the AI said and did, and the outcome. */
export function transcriptMarkdown(session: Pick<SessionInfo, "name" | "id" | "createdAt">, runs: readonly TranscriptRun[], layerName: (id: string) => string = (id) => id): string {
  const out = [`# ${plain(session.name)}`, "", `vanGogh AI session \`${plain(session.id)}\` · started ${plain(session.createdAt)}`, ""];
  for (const r of runs) {
    const i = r.info;
    out.push(`## ${plain(i.createdAt)}`, "", quote(plain(i.prompt)), "");
    for (const text of i.steering ?? []) out.push(quote(plain(text)), "");
    out.push(`Agent ${plain(i.provider ?? "unknown")}`, "");
    if (i.requestedModel && i.requestedModel !== i.model) out.push(`Requested model ${plain(i.requestedModel)}`, "");
    if (i.effort) out.push(`Reasoning effort ${plain(i.effort)}`, "");
    for (const warning of i.warnings ?? []) out.push(`Notice · ${plain(warning)}`, "");
    out.push(`Scope: ${i.scope.length ? i.scope.map((id) => `${plain(layerName(id))} (${id})`).join(", ") : "whole file"} · model ${plain(i.model)}`, "");
    if (r.text.trim()) out.push(plain(r.text.trim()), "");
    if (r.steps.length) {
      out.push("Steps:", "");
      for (const s of r.steps) {
        out.push(`- ${s.ok ? "✓" : "✕"} \`${plain(s.tool)}\` ${plain(s.summary)}`.trimEnd());
      }
      out.push("");
    }
    const outcome = [`**${STATUS[i.status]}**`, plain(i.summary ?? ""), plain(i.error ?? "")].filter(Boolean).join(" — ");
    out.push(outcome, "");
    const work = transcriptWork(i, layerName);
    for (const { item, pending, evidence } of work?.linked ?? []) {
      out.push((pending ? "Still open · " : "") + plain(item.expected), "");
      for (const line of evidence) out.push(plain(line), "");
    }
    for (const item of work?.open ?? []) out.push(`Still open · ${plain(item)}`, "");
    for (const { text, names } of work?.notes ?? []) out.push(plain(names ? `${text} · ${names}` : text), "");
    if (work?.note) out.push(work.note, "");
    if (i.stoppedEarly && !i.error?.includes(i.stoppedEarly)) out.push(`Stopped early · ${plain(i.stoppedEarly)}`, "");
  }
  return out.join("\n").replace(/\n{3,}/g, "\n\n").trimEnd() + "\n";
}

/** "Fix spacing: login?" → "Fix spacing- login-.md" (safe on every OS). */
export function transcriptFileName(name: string): string {
  const clean = name.replace(/[\\/:*?"<>|\u0000-\u001f]/g, "-").trim().slice(0, 80) || "session";
  return `${clean}.md`;
}
