import type { NodeId } from "@vangogh/engine";
import { Button } from "@vangogh/ui";
import { IconArrowRight, IconChanged, IconCheck, IconChevronDown, IconChevronRight, IconClose, IconLocate, IconMinus, IconPlus, IconWarning } from "@vangogh/ui/icons";
import { useState, type ReactNode } from "react";
import { HoldButton } from "../../components/HoldButton";
import { plural } from "../../lib/text";
import { holdHint } from "../ai/AiControls";
import { acceptChanges, rejectChanges } from "../ai/runs";
import { fitSelection } from "../canvas/viewport";
import { useEditor } from "../store";
import { pickLayer, pickProp, safeAcceptance, type LayerChange, type PropChange } from "./changes";

/*
 * One change in the Review panel (Atelier R-02): the layer, then each property's current → suggested
 * value. Collapsed, a row is a readable diff. Open, it shows every property and the decision for it:
 * the whole layer, or the one property picked inside it. Conflicts answer with Keep mine; a
 * deletion the gate holds is accepted by holding.
 */

const KIND_ICON = { added: <IconPlus />, removed: <IconMinus />, changed: <IconChanged />, replaced: <IconChanged /> } as const;
const KIND_LABEL = { added: "Added", removed: "Removed", changed: "Changed", replaced: "Replaced" } as const;

function show(id: NodeId) {
  const st = useEditor.getState();
  st.select([id]);
  requestAnimationFrame(() => fitSelection());
}

function Swatch({ color }: { color?: string | null }) {
  return color ? <span className="rv-swatch" style={{ background: color }} aria-hidden="true" /> : null;
}

function Values({ prop }: { prop: PropChange }) {
  if (prop.linked) return <span className="rv-prop__values">{plural(prop.linked.length, "linked edit")}</span>;
  return (
    <span className="rv-prop__values u-num">
      <span className="rv-prop__before u-truncate" title={prop.before ?? undefined}>
        <Swatch color={prop.beforeColor} />
        {prop.before ?? "—"}
      </span>
      <IconArrowRight className="rv-prop__arrow" aria-hidden="true" />
      <span className="rv-prop__after u-truncate" title={prop.after ?? undefined}>
        <Swatch color={prop.afterColor} />
        {prop.after ?? "—"}
      </span>
    </span>
  );
}

function Label({ prop }: { prop: PropChange }) {
  return (
    <span className="rv-prop__label">
      {prop.label}
      {prop.conflict ? <IconWarning className="rv-prop__conflict" aria-label="Conflict" /> : null}
    </span>
  );
}

// Native disabled drops keyboard focus during a recheck. Keep Enter on
// this button so it cannot start editing the selected layer underneath.
function KeepMine({ label, waiting, reject }: { label: string; waiting: boolean; reject: () => void }) {
  return (
    <Button variant="secondary" aria-label={`Keep mine · Reject ${label}`} aria-disabled={waiting || undefined}
      onClick={() => { if (!waiting) reject(); }}>
      Keep mine
    </Button>
  );
}

/** Reject and Accept for one property, or Keep mine when you edited it since. */
function PropAnswers({ runId, change, prop, waiting, review }: { runId: string; change: LayerChange; prop: PropChange; waiting: boolean; review: ReactNode }) {
  const what = `the ${prop.label.toLowerCase()} change`;
  const name = prop.label.toLowerCase();
  if (prop.conflict) return <KeepMine label={name} waiting={waiting} reject={() => rejectChanges(runId, [pickProp(change, prop)], what)} />;
  return <>
    <Button variant="secondary" icon={<IconClose />} disabled={waiting} aria-label={`Reject ${name}`} onClick={() => rejectChanges(runId, [pickProp(change, prop)], what)}>Reject</Button>
    {review ?? <Button variant="primary" icon={<IconCheck />} disabled={waiting}
      aria-label={`Accept ${name}`} onClick={() => acceptChanges(runId, [pickProp(change, prop)], what)}>Accept</Button>}
  </>;
}

/** In a suggestion the destructive gate holds, its deletions are the destructive changes. */
const isDestructive = (gate: string | null, change: LayerChange) => !!gate && (change.kind === "removed" || change.replaces !== undefined);

/** Reject and Accept for the whole layer: Keep mine when it's blocked, a hold for a gated deletion. */
function LayerAnswers({ runId, gate, change, waiting, review }: { runId: string; gate: string | null; change: LayerChange; waiting: boolean; review: ReactNode }) {
  const safe = safeAcceptance([change], null);
  const what = `the changes to “${change.name}”`;
  const replace = change.replaces !== undefined;
  const original = change.replaces ?? change.name;
  if (change.blocked || change.blockedDeletion) {
    return <KeepMine label={`changes to ${change.name}`} waiting={waiting} reject={() => rejectChanges(runId, [pickLayer(change)], what)} />;
  }
  return <>
    <Button variant="secondary" icon={<IconClose />} disabled={waiting} aria-label={`Reject all changes to ${change.name}`}
      onClick={() => rejectChanges(runId, [pickLayer(change)], what)}>Reject</Button>
    {review ?? (isDestructive(gate, change) ? (
      <HoldButton size="md" label={`Hold to accept ${replace ? "replacing" : "deleting"} ${original}`} disabled={waiting}
        onConfirm={() => acceptChanges(runId, [pickLayer(change)], `the ${replace ? "replacement" : "deletion"} of “${original}”`)}
        onEarlyRelease={(k) => holdHint(k, `${replace ? "Replaces" : "Deletes"} “${original}”`)}>
        {replace ? "Hold to replace" : "Hold to delete"}
      </HoldButton>
    ) : (
      <Button variant="primary" icon={<IconCheck />} disabled={waiting || safe?.length === 0}
        aria-label={`Accept ${safe ? "non-conflicting" : "all"} changes to ${change.name}`}
        onClick={() => acceptChanges(runId, [pickLayer(change)], what)}>Accept</Button>
    ))}
  </>;
}

export function LayerRow({ runId, gate, change, live, first, open, onToggle, waiting, reviewComponent }: {
  runId: string; gate: string | null; change: LayerChange; live: boolean; first: boolean; open: boolean; onToggle: () => void; waiting: boolean;
  reviewComponent: (id: NodeId) => void;
}) {
  const [picked, setPicked] = useState<string | null>(null);
  const props = change.props;
  // One property and no move: the property is the layer's whole decision.
  const single = props.length === 1 && !change.moved ? props[0]! : null;
  const target = single ?? props.find((p) => p.paths.join(",") === picked) ?? null;
  const conflict = change.blocked || change.blockedDeletion || props.some((p) => p.conflict);
  const main = change.requiredComponent;
  const review = main && (!target || target.paths.some((path) => path === main.path))
    ? <Button variant="secondary" onClick={() => reviewComponent(main.id)}>Review component</Button>
    : null;
  const answers = (
    <div className="rv-answers">
      {live ? <Button variant="ghost" className="rv-answers__show" icon={<IconLocate />} aria-label={`Show ${change.name}`} onClick={() => show(change.id)}>Show</Button> : null}
      <span className="rv-answers__decide">
        {target ? <PropAnswers runId={runId} change={change} prop={target} waiting={waiting} review={review} />
          : <LayerAnswers runId={runId} gate={gate} change={change} waiting={waiting} review={review} />}
      </span>
    </div>
  );
  return (
    <div className="rv-layer" data-kind={change.kind} data-open={open || undefined} data-destructive={isDestructive(gate, change) || undefined}>
      <button type="button" className="rv-layer__toggle" aria-expanded={open} data-first-change={first || undefined} onClick={onToggle}>
        <span className="rv-layer__icon" data-kind={change.kind} role="img" aria-label={KIND_LABEL[change.kind]}>{KIND_ICON[change.kind]}</span>
        <span className="rv-layer__name u-truncate">{change.name}</span>
        {conflict ? <IconWarning className="rv-layer__conflict" aria-label="Conflict" /> : null}
        {open ? <IconChevronDown className="rv-layer__chevron" aria-hidden="true" /> : <IconChevronRight className="rv-layer__chevron" aria-hidden="true" />}
      </button>
      {change.ordered ? <p className="rv-layer__note">
        {change.kind === "added" ? `Moves ${plural(change.ordered, "layer")} inside.` : `Auto layout includes the order of ${plural(change.ordered, "layer")}.`}
      </p> : null}
      {!open ? (
        props.length === 1 ? (
          <div className="rv-prop rv-prop--summary"><Label prop={props[0]!} /><Values prop={props[0]!} /></div>
        ) : props.length > 1 ? (
          <p className="rv-layer__note">{plural(props.length + (change.moved ? 1 : 0), "change")}</p>
        ) : change.moved ? <p className="rv-layer__note">Moves this layer.</p> : null
      ) : (
        <div className="rv-layer__body">
          {change.linked?.map((edit, i) => <p key={i} className="rv-layer__note">{edit}</p>)}
          {props.map((p) => {
            const key = p.paths.join(",");
            const selected = !single && picked === key;
            return (
              <div key={key} className="rv-prop" data-conflict={p.conflict || undefined} data-selected={selected || undefined}>
                {single ? <><Label prop={p} /><Values prop={p} /></> : (
                  <button type="button" className="rv-prop__pick" aria-pressed={selected} title={selected ? "Decide the whole layer" : `Decide only ${p.label.toLowerCase()}`}
                    onClick={() => setPicked(selected ? null : key)}>
                    <Label prop={p} /><Values prop={p} />
                  </button>
                )}
                {p.linked?.map((edit, i) => <p key={i} className="rv-layer__note">{edit}</p>)}
                {(selected || single === p) ? answers : null}
              </div>
            );
          })}
          {change.blocked ? <p className="rv-layer__note" data-tone="attention"><IconWarning aria-hidden="true" />{change.blocked}</p> : null}
          {review && main ? <p className="rv-layer__note">This change needs the new component “{main.name}”.</p> : null}
          {change.moved ? <p className="rv-layer__note">{props.length ? "A decision on a property also decides this layer’s move." : "Moves this layer."}</p> : null}
          {change.kind === "added" && !main ? <p className="rv-layer__note">New layers in the same group are decided together.</p> : null}
          {target ? null : answers}
        </div>
      )}
    </div>
  );
}
