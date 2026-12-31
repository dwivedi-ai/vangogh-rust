import type { LintFinding, LintFix, NodeId, Verification } from "@vangogh/engine";
import { IconCheck, IconChevronRight } from "@vangogh/ui/icons";
import { useState, type ReactNode } from "react";
import { revealSelection } from "../canvas/viewport";
import { run } from "../doc/actions";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { hintLabel, isHint, isNote, noteLabel, propertyLabel, verificationLine } from "../checks/lintDelta";
import { useEditor } from "../store";

/*
 * A suggestion's verification record (verify before show, S4.6b + D32/5.13): what its changes do
 * to the design lint and to the design system, as one calm line at the lowest weight — never red,
 * never a badge. When it found something the line expands: findings, colours left off the
 * variables, detached copies, the shares that moved. Hovering one highlights its layer, clicking
 * selects it. Fixes are commands the person runs, one at a time (nothing pre-selected, nothing
 * fixed silently); they're offered once the changes are on the canvas (accepted), since before
 * that the layer isn't what the fix would change.
 */

function select(id: NodeId, pageId?: string) {
  const st = useEditor.getState();
  if (pageId && st.pageId !== pageId) st.setPage(pageId);
  st.select([id]);
  requestAnimationFrame(() => revealSelection());
}

const fixId = (runId: string, fix: LintFix) => `${runId}:${fix.command}:${JSON.stringify(fix.args)}`;

/** A bind fix is done once its layers are bound to its variable (by it, or by hand since). */
function bindDone(fix: LintFix): (s: { doc: { get(id: NodeId): { boundVariables?: Record<string, NodeId> } | undefined } | null }) => boolean {
  const a = (fix.args ?? {}) as { ids?: NodeId[]; path?: string; variable?: NodeId };
  return (s) => fix.command === "variable.bind" && !!a.ids?.length && !!a.path && a.ids.every((id) => s.doc?.get(id)?.boundVariables?.[a.path!] === a.variable);
}

const Fixed = () => (
  <span className="rv-lint__fixed">
    <IconCheck aria-hidden /> Fixed
  </span>
);

function FixButton({ fix, runId }: { fix: LintFix; runId: string }) {
  const fixKey = fixId(runId, fix);
  const done = useEditor((s) => s.appliedFixes?.has(fixKey));
  const bound = useDoc(bindDone(fix));
  if (done || bound) return <Fixed />;
  return (
    <button
      type="button"
      className="rv-lint__fix"
      title={fix.label}
      onClick={async () => {
        const { fileId } = useEditor.getState();
        if (await run({ command: fix.command, args: fix.args as Record<string, unknown> })) {
          useEditor.setState((s) => s.fileId === fileId ? { appliedFixes: new Set(s.appliedFixes).add(fixKey) } : s);
        }
      }}
    >
      Fix
    </button>
  );
}

/** A row naming a layer: hover highlights it, click selects it (a layer the suggestion adds exists once accepted). */
function LayerItem({ id, pageId, children, action }: { id: NodeId; pageId?: string; children: ReactNode; action?: ReactNode }) {
  const live = useDoc((s) => !!s.doc?.get(id));
  return (
    <li className="rv-lint__row">
      <button
        type="button"
        className="rv-lint__item"
        disabled={!live}
        title={live ? "Select the layer" : "A layer this suggestion adds: accept it to select it"}
        onClick={() => select(id, pageId)}
        onMouseEnter={() => live && useEditor.getState().setHover(id)}
        onMouseLeave={() => useEditor.getState().setHover(null)}
      >
        {children}
      </button>
      {action}
    </li>
  );
}

function Finding({ f, runId, fixable }: { f: LintFinding; runId: string; fixable: boolean }) {
  const name = useDoc((s) => s.doc?.get(f.nodeId)?.name ?? "");
  // Hints and notes are named in a few words, with the full message as the why.
  const label = isHint(f) ? hintLabel(f) : isNote(f) ? noteLabel(f) : null;
  return (
    <LayerItem id={f.nodeId} pageId={f.pageId} action={fixable && f.fix?.available ? <FixButton fix={f.fix} runId={runId} /> : undefined}>
      <span className="rv-lint__what">{label ?? f.message}</span>
      {label ? <span className="rv-lint__why">{f.message}</span> : null}
      {name ? <span className="rv-lint__layer u-truncate">{name}</span> : null}
    </LayerItem>
  );
}

/** A check with nothing to act on: no findings, unbound colours or detached copies (A-08 folds
 * it into a run's details). Issues, hints, notes and system findings always stay in view. */
export function verificationClean(verification: Verification | null | undefined): boolean {
  const line = verificationLine(verification);
  if (!line) return true;
  return !line.issues.length && !line.hints.length && !line.notes.length && !line.system?.unbound.length && !line.system?.detached.length;
}

export function VerificationLine({ verification, runId, fixable = false }: { verification?: Verification | null; runId: string; fixable?: boolean }) {
  const [open, setOpen] = useState(false);
  const line = verificationLine(verification);
  if (!line) return null;
  const sys = line.system;
  const found = [...line.issues, ...line.hints, ...line.notes];
  const shares = sys?.shares ?? [];
  const evidence = verification?.system?.evidence;
  const expandable = evidence?.length || found.length || sys?.unbound.length || sys?.detached.length || shares.length;
  if (!expandable) return <p className="rv-lint__line">{line.text}</p>;
  const fixes = found.some((f) => f.fix?.available) || !!sys?.unbound.some((u) => u.fix?.available);
  const doc = docSnapshot().doc;
  return (
    <div className="rv-lint">
      <button type="button" className="rv-lint__line rv-lint__toggle" aria-expanded={open} title={line.text} onClick={() => setOpen((o) => !o)}>
        <IconChevronRight className="rv-lint__chevron" data-open={open || undefined} aria-hidden="true" />
        <span className="u-truncate">{line.text}</span>
      </button>
      {open ? (
        <div className="rv-lint__body">
          {evidence?.map(({ text }, i) => <p key={i}>{text}</p>)}
          {found.length ? (
            <ul className="rv-lint__list" aria-label="Design check">
              {found.map((f, i) => (
                <Finding key={`${f.rule}-${f.nodeId}-${i}`} f={f} runId={runId} fixable={fixable} />
              ))}
              {line.more > 0 ? <li className="rv-lint__more">…and {line.more} more: the Design check lists them once it's accepted</li> : null}
            </ul>
          ) : null}
          {sys?.unbound.length ? (
            <ul className="rv-lint__list" aria-label="Unbound colors">
              <li className="rv-lint__group">Colors not bound to variables</li>
              {sys.unbound.map((u, i) => (
                <UnboundItem key={`${u.nodeId}:${u.property}:${i}`} u={u} runId={runId} fixable={fixable} />
              ))}
              {sys.unboundMore > 0 ? <li className="rv-lint__more">…and {sys.unboundMore} more</li> : null}
            </ul>
          ) : null}
          {sys?.detached.length ? (
            <ul className="rv-lint__list" aria-label="Detached copies">
              <li className="rv-lint__group">Copies of components, not instances</li>
              {sys.detached.map((d) => (
                <LayerItem key={d.nodeId} id={d.nodeId}>
                  <span className="rv-lint__what">{doc?.get(d.nodeId)?.name ?? "A new layer"}</span>
                  <span className="rv-lint__layer u-truncate">copies {doc?.get(d.component)?.name ?? "a component"}: an instance would follow its changes</span>
                </LayerItem>
              ))}
            </ul>
          ) : null}
          {shares.length ? (
            <dl className="rv-lint__shares">
              {shares.map(([label, change]) => (
                <div key={label}>
                  <dt>{label}</dt>
                  <dd className="u-num">{change}</dd>
                </div>
              ))}
            </dl>
          ) : null}
          {fixes && !fixable ? <p className="rv-lint__more">Fixes show here once it's accepted.</p> : null}
        </div>
      ) : null}
    </div>
  );
}

function UnboundItem({ u, runId, fixable }: { u: { nodeId: NodeId; property: string; color: string; fix?: LintFix }; runId: string; fixable: boolean }) {
  const name = useDoc((s) => s.doc?.get(u.nodeId)?.name ?? "");
  // Bound since (by this Fix or by hand): it says so.
  const bound = useDoc((s) => !!s.doc?.get(u.nodeId)?.boundVariables?.[u.property]);
  return (
    <LayerItem
      id={u.nodeId}
      action={!fixable ? undefined : bound ? <Fixed /> : u.fix?.available ? <FixButton fix={u.fix} runId={runId} /> : <span className="rv-lint__nofix">No variable has this color</span>}
    >
      <span className="rv-lint__what rv-lint__color">
        <span className="rv-swatch" style={{ background: u.color }} aria-hidden="true" />
        <span className="u-num">{u.color.toUpperCase()}</span>
        <span className="rv-lint__layer">{propertyLabel(u.property)}</span>
      </span>
      {name ? <span className="rv-lint__layer u-truncate">{name}</span> : null}
    </LayerItem>
  );
}
