import type { NodeId } from "@vangogh/engine";
import { Button, EmptyState, IconButton, PanelHeader, Popover, PopoverContent, PopoverTrigger, ScrollArea, Skeleton, Spinner, Tooltip, toast } from "@vangogh/ui";
import { useQueryClient } from "@tanstack/react-query";
import { IconAdjust, IconAlert, IconChevronRight, IconClose, IconFix, IconInfo, IconReview, IconSuccess, IconWarning } from "@vangogh/ui/icons";
import { useEffect, useMemo, useState } from "react";
import { ApiError, type LintFinding, type LintRuleInfo } from "../../api";
import { errorMessage, keys, refetchAfterEdits, useFileLint, useLintRules, useSaveLintRules } from "../../api/queries";
import { plural } from "../../lib/text";
import { revealSelection } from "../canvas/viewport";
import { canFix, fixCount, fixesToApply, groupFindings, rulesByCategory, scoreTone, withRule, type CheckFix, type FindingGroup } from "./designCheck";
import { isHint } from "./lintDelta";
import { activeSession, useDoc } from "../doc/useFileSync";
import { useEditor, type CheckScope } from "../store";

/*
 * Design check (TODO P5.8.1 / P8.4): the file's lint findings (vangogh-lint through `GET
 * /api/files/:id/lint`) in the right panel — a health score, findings grouped by category, most
 * severe first. Click a finding to select its layer and bring it into view (hover highlights it); Fix runs
 * the registered command the finding suggests (undoable), Fix all applies every fix as one undo
 * step. Rules can be switched off per project (`lint.json`). Results follow edits.
 */

const SCOPES: { value: CheckScope; label: string }[] = [
  { value: "page", label: "Page" },
  { value: "selection", label: "Selection" },
  { value: "file", label: "File" },
];

const SEVERITY_ICON = { error: <IconAlert />, warning: <IconWarning />, info: <IconInfo /> } as const;
const SEVERITY_LABEL = { error: "Error", warning: "Warning", info: "Note" } as const;

function show(f: LintFinding) {
  const st = useEditor.getState();
  if (st.pageId !== f.pageId) st.setPage(f.pageId);
  st.select([f.nodeId]);
  requestAnimationFrame(() => revealSelection());
}

/** Run fixes as one undo step; returns how many failed. */
async function applyFixes(fixes: CheckFix[]): Promise<number> {
  const session = activeSession();
  if (!session) return fixes.reduce((n, f) => n + fixCount(f), 0);
  const mergeKey = `design-check-${Date.now()}`;
  let failed = 0;
  for (const f of fixes) {
    try {
      await session.exec(f.command, f.args, { mergeKey });
    } catch {
      failed += fixCount(f);
    }
  }
  return failed;
}

async function fixAll(findings: readonly LintFinding[], what: string) {
  const fixes = fixesToApply(findings);
  if (!fixes.length) return;
  const failed = await applyFixes(fixes);
  const total = fixes.reduce((n, f) => n + fixCount(f), 0);
  const done = total - failed;
  if (failed === 0) toast({ tone: "success", title: `Fixed ${plural(done, "problem")}`, description: `${what} · one undo step` });
  else toast({ tone: "danger", title: `Fixed ${done} of ${total}`, description: `${plural(failed, "fix", "fixes")} no longer applied: the design changed since the check. They run again with fresh results.` });
}

function FindingRow({ f, name }: { f: LintFinding; name: string }) {
  const [busy, setBusy] = useState(false);
  // A design-sense hint: the lowest weight, and no Fix (taste the owner may keep).
  const hint = isHint(f);
  const fix = hint ? undefined : f.fix;
  return (
    <li
      className="dc-finding"
      data-severity={f.severity}
      data-hint={hint || undefined}
      onMouseEnter={() => useEditor.getState().setHover(f.nodeId)}
      onMouseLeave={() => useEditor.getState().setHover(null)}
    >
      <button type="button" className="dc-finding__main" onClick={() => show(f)} title="Select the layer and bring it into view">
        <span className="dc-finding__icon" aria-label={hint ? "Hint" : SEVERITY_LABEL[f.severity]}>
          {SEVERITY_ICON[f.severity]}
        </span>
        <span className="dc-finding__text">
          <span className="dc-finding__message">{f.message}</span>
          <span className="dc-finding__layer u-truncate">{name || f.nodeId}</span>
        </span>
      </button>
      {fix?.available ? (
        <Tooltip content={fix.label}>
          <Button
            size="sm"
            variant="secondary"
            className="dc-finding__fix"
            loading={busy}
            onClick={async () => {
              setBusy(true);
              const failed = await applyFixes([{ command: fix.command, args: fix.args as Record<string, unknown> }]);
              setBusy(false);
              if (failed) toast({ tone: "danger", title: "Couldn't apply the fix", description: "The design changed since the check; it runs again with fresh results." });
            }}
          >
            Fix
          </Button>
        </Tooltip>
      ) : fix ? (
        <Tooltip content={fix.reason ?? "This fix isn't available yet."}>
          <span className="dc-finding__nofix" tabIndex={0} aria-label={`No automatic fix: ${fix.reason ?? ""}`}>
            <IconInfo />
          </span>
        </Tooltip>
      ) : null}
    </li>
  );
}

function Group({ g, names }: { g: FindingGroup; names: Map<NodeId, string> }) {
  const [open, setOpen] = useState(true);
  return (
    <section className="dc-group" aria-label={g.category.label}>
      <div className="dc-group__head">
        <button type="button" className="dc-group__toggle" aria-expanded={open} onClick={() => setOpen((o) => !o)} title={g.category.blurb}>
          <IconChevronRight className="dc-group__chevron" data-open={open || undefined} />
          <span>{g.category.label}</span>
          <span className="dc-group__count u-num">{g.findings.length}</span>
        </button>
        {g.fixable > 1 ? (
          <Button size="sm" variant="ghost" icon={<IconFix />} onClick={() => void fixAll(g.findings, g.category.label)}>
            Fix {g.fixable}
          </Button>
        ) : null}
      </div>
      {open ? (
        <ul className="dc-group__list">
          {g.findings.map((f, i) => (
            <FindingRow key={`${f.rule}-${f.nodeId}-${i}`} f={f} name={names.get(f.nodeId) ?? ""} />
          ))}
        </ul>
      ) : null}
    </section>
  );
}

function Rules({ projectId, fileId }: { projectId: string; fileId: string }) {
  const q = useLintRules(projectId);
  const save = useSaveLintRules(projectId, fileId);
  // Switches flip at once; the saved rules replace this when the server answers.
  const [optimistic, setOptimistic] = useState<Record<string, boolean>>({});
  const toggle = (r: LintRuleInfo, on: boolean) => {
    if (!q.data) return;
    setOptimistic((o) => ({ ...o, [r.id]: on }));
    save.mutate(withRule(q.data.saved, r.id, on), {
      onError: (err) => toast({ tone: "danger", title: "Couldn't save the rules", description: errorMessage(err) }),
      onSettled: () => setOptimistic(({ [r.id]: _, ...rest }) => rest),
    });
  };
  const custom = Object.keys(q.data?.saved ?? {}).length > 0;
  return (
    <div className="dc-rules">
      <div className="dc-rules__head">
        <span className="dc-rules__title">Rules for this project</span>
        {custom ? (
          <button type="button" className="dc-rules__reset" disabled={save.isPending} onClick={() => save.mutate({})}>
            Reset
          </button>
        ) : null}
      </div>
      {q.isPending ? (
        <div className="dc-rules__loading">
          <Skeleton width="80%" height="var(--ui-size-10)" />
          <Skeleton width="60%" height="var(--ui-size-10)" />
        </div>
      ) : q.isError ? (
        <p className="list-note">{errorMessage(q.error)}</p>
      ) : (
        rulesByCategory(q.data.rules).map(({ category, rules }) => (
          <fieldset key={category.id} className="dc-rules__group">
            <legend>{category.label}</legend>
            {rules.map((r) => (
              <label key={r.id} className="dc-rule" title={r.description}>
                <input type="checkbox" checked={optimistic[r.id] ?? r.enabled} disabled={save.isPending} onChange={(e) => toggle(r, e.target.checked)} />
                <span className="dc-rule__title">{r.title}</span>
              </label>
            ))}
          </fieldset>
        ))
      )}
      <p className="dc-rules__note">Saved in the project's .vangogh/config/lint.json; the AI's design checks use them too.</p>
    </div>
  );
}

/** Open or close the Design check (it replaces the comments and properties panels while open). */
export function toggleDesignCheck() {
  const s = useEditor.getState();
  if (s.checkPanel) return s.setCheckPanel(false);
  if (s.tool === "comment") s.setTool("move");
  s.setCheckPanel(true);
}

export function DesignCheckPanel() {
  const close = () => useEditor.getState().setCheckPanel(false);
  const fileId = activeSession()?.fileId ?? "";
  const projectId = useEditor((s) => s.projectId);
  const scope = useEditor((s) => s.checkScope);
  const setScope = useEditor((s) => s.setCheckScope);
  const pageId = useEditor((s) => s.pageId);
  const selection = useEditor((s) => s.selection);
  const ids = scope === "page" ? (pageId ? [pageId] : []) : scope === "selection" ? selection : [];
  const waiting = scope === "selection" && ids.length === 0;
  const qc = useQueryClient();
  useEffect(() => {
    const session = activeSession();
    return session && fileId ? refetchAfterEdits(qc, session, keys.fileLints(fileId)) : undefined;
  }, [qc, fileId]);
  const q = useFileLint(fileId, ids, !waiting && (scope !== "page" || !!pageId));
  const findings = useMemo(() => q.data?.findings ?? [], [q.data]);
  const groups = useMemo(() => groupFindings(findings), [findings]);
  const names = useDoc(
    (s) => new Map(findings.map((f) => [f.nodeId, s.doc?.get(f.nodeId)?.name ?? ""] as const)),
    (a, b) => a.size === b.size && [...a].every(([k, v]) => b.get(k) === v),
  );
  const [rulesOpen, setRulesOpen] = useState(false);
  const summary = q.data?.summary;
  const tone = summary ? scoreTone(summary.score) : null;
  const fixable = findings.filter(canFix).length;
  const hints = findings.filter(isHint).length;
  const scopeLabel = scope === "page" ? "this page" : scope === "selection" ? "the selection" : "this file";

  return (
    <aside className="right-panel dc-panel" aria-label="Design check">
      <PanelHeader
        title="Design check"
        actions={
          <>
            {q.isFetching && !q.isPending ? <Spinner label="Checking" /> : null}
            {projectId ? (
              <Popover open={rulesOpen} onOpenChange={setRulesOpen}>
                <PopoverTrigger asChild>
                  <IconButton label="Rules" icon={<IconAdjust />} size="sm" />
                </PopoverTrigger>
                <PopoverContent align="end" className="dc-rules-pop">
                  <Rules projectId={projectId} fileId={fileId} />
                </PopoverContent>
              </Popover>
            ) : null}
            <IconButton label="Close design check" icon={<IconClose />} size="sm" onClick={close} />
          </>
        }
      />
      <div className="dc-scope">
        <div className="seg" role="radiogroup" aria-label="Check">
          {SCOPES.map((s) => (
            <button key={s.value} type="button" role="radio" aria-checked={scope === s.value} tabIndex={scope === s.value ? 0 : -1} className="seg__btn" onClick={() => setScope(s.value)}>
              {s.label}
            </button>
          ))}
        </div>
      </div>
      <ScrollArea className="right-panel__scroll">
        {waiting ? (
          <EmptyState icon={<IconReview />} title="Select layers to check" description="Or check the whole page or file." />
        ) : q.isPending ? (
          <div className="dc-loading" aria-busy="true">
            <Skeleton width="var(--ui-size-56)" height="var(--ui-size-28)" />
            <Skeleton width="70%" height="var(--ui-size-10)" />
            <Skeleton width="90%" height="var(--ui-size-10)" />
            <Skeleton width="60%" height="var(--ui-size-10)" />
          </div>
        ) : q.isError ? (
          <div className="dc-error" role="alert">
            <EmptyState
              icon={<IconAlert />}
              title={q.error instanceof ApiError && q.error.status === 400 ? "The project's lint rules are invalid" : "Couldn't run the design check"}
              description={errorMessage(q.error)}
            />
            <Button size="sm" variant="secondary" onClick={() => void q.refetch()}>
              Try again
            </Button>
          </div>
        ) : summary && tone ? (
          <div className="dc-body" data-stale={q.isPlaceholderData || undefined}>
            <div className="dc-score" data-tone={tone.tone}>
              <div className="dc-score__value u-num" aria-label={`Health score ${summary.score} of 100`}>
                {summary.score}
              </div>
              <div className="dc-score__text">
                <span className="dc-score__label">{tone.label}</span>
                <span className="dc-score__counts u-num">
                  {summary.total
                    ? [summary.errors && plural(summary.errors, "error"), summary.warnings && plural(summary.warnings, "warning"), summary.infos - hints && plural(summary.infos - hints, "note"), hints && plural(hints, "hint")].filter(Boolean).join(" · ")
                    : `${plural(summary.nodesChecked, "layer")} checked`}
                </span>
              </div>
              {fixable > 1 ? (
                <Button size="sm" variant="primary" icon={<IconFix />} className="dc-score__fix" onClick={() => void fixAll(findings, `All fixable problems on ${scopeLabel}`)}>
                  Fix all {fixable}
                </Button>
              ) : null}
              <div className="dc-score__bar" aria-hidden="true">
                <span style={{ width: `${summary.score}%` }} />
              </div>
            </div>
            {groups.length ? (
              groups.map((g) => <Group key={g.category.id} g={g} names={names} />)
            ) : (
              <EmptyState icon={<IconSuccess />} title="No problems found" description={`${plural(summary.nodesChecked, "layer")} on ${scopeLabel} pass every rule.`} />
            )}
          </div>
        ) : null}
      </ScrollArea>
    </aside>
  );
}
